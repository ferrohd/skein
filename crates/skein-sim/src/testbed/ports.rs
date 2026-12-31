// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The systems the testbed drives, one trait per system and consumer (AGENTS.md: external systems
//! behind ports): hwsim and nl80211 for radios, the namespace files for network namespaces,
//! rtnetlink for links, wmediumd for the medium and, once started, its links' SNRs ([`Air`]), NixOS's
//! containers for the nodes, and hwsim's debugfs for radar ([`Radar`]). A port with one consumer
//! lives with it: the EUDs' announcements with their nodes' translation tables
//! (`announce::Announcements`), and the sockets in the namespaces for the flows
//! (`traffic::Sockets`).
//!
//! Each system's consumers are the setup and its teardown ([`Radios`], [`Namespaces`], [`Links`],
//! [`Medium`], [`Containers`]), the play of a run's events ([`RadioPower`], [`LinkEvents`],
//! [`ContainerPower`], [`Radar`]) and `clean`, which removes what an earlier run left
//! ([`LeftoverNamespaces`], [`LeftoverMedium`], [`LeftoverContainers`]). A play trait that acts on
//! what the setup made extends the setup's, whose proof it takes. A testbed's ports are one
//! [`PortSet`].
//!
//! Each operation that builds is all or nothing, and returns what only it makes: a started medium,
//! a namespace held open ([`NetnsFd`]), a created radio, a prepared container. The operation that
//! undoes it takes it back, so a rollback can undo only what was done. What acts in a namespace
//! takes what it acts on [`Placed`] in its own namespace, or a [`PlacedVeth`].
//!
//! Each system's ports fail with its own error, which holds only what that system can fail with:
//! [`RadioError`], [`NetnsError`], [`LinkError`], [`MediumError`], [`ContainerError`] and
//! [`RadarError`]. A step of the setup, of the play or of the removal, which acts through any of
//! them, holds the one that failed as a [`PortError`], with its text, its sources and its label.
//! Work in a namespace the testbed holds, which the links, the flows, the metrics and the
//! announcements do, fails to start with an error of its own: [`NotHeld`] for a namespace the
//! testbed lacks ([`Entrances::get`]), [`EnterError`] for one its thread cannot enter
//! (`netns::in_netns`).

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::io;
use std::num::ParseIntError;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Arc;

use skein_common::identity::NodeId;
use skein_common::radio::Khz;
use skein_common::tx_power::TxLevel;
use skein_systemd::SystemdError;
use thiserror::Error;
use tokio::task::JoinError;
use tokio_util::sync::{CancellationToken, DropGuard};

use super::netlink::{NetlinkError, NoChannelMax};
use super::plan::{EudVeth, Netns, NodeBed, NodeContainer, Radio, VethEnd};
use super::units::Unit;
use super::wmediumd::WmediumdConfig;
use super::wserver::{SnrUpdate, WserverError};

/// The ports of a testbed, one type per system: what a setup builds with, its play acts on and its
/// teardown removes ([`Ports`](super::lifecycle::Ports)). simhost's are the kernel's and systemd's
/// ([`Simhost`](super::session::Simhost)); the tests' are fakes.
pub(crate) trait PortSet {
    /// hwsim radios: made by the setup, destroyed by its teardown and at a power-off.
    type Radios: RadioPower + fmt::Debug + Send + Sync;
    /// Network namespaces.
    type Namespaces: Namespaces + fmt::Debug + Send;
    /// Network interfaces: the EUD links, made by the setup and set by the play.
    type Links: Links + LinkEvents + fmt::Debug + Send + Sync;
    /// The medium.
    type Medium: Medium + fmt::Debug + Send;
    /// The nodes' containers: prepared and booted by the setup, powered by the play.
    type Containers: ContainerPower + fmt::Debug + Sync;
    /// The radios' radar.
    type Radar: Radar + fmt::Debug + Send;
}

/// What the containers port of the port set `P` prepares.
pub(crate) type Prepared<P> = <<P as PortSet>::Containers as Containers>::Prepared;

/// hwsim radios as the setup makes them and its teardown destroys them (generic netlink:
/// `MAC80211_HWSIM`, `nl80211`); a power-on makes a node's again as the setup did. Its methods take
/// `&self`, so the play makes nodes' radios while it goes on (ADR-108 item 7).
pub(crate) trait Radios {
    /// A radio [`Self::create`] made, which [`Self::move_to`] takes: it goes in its node's
    /// namespace.
    type Created: InNetns + fmt::Debug + Send;

    /// Creates `radio` in simhost's namespace, where wmediumd runs (ADR-090).
    fn create(
        &self,
        radio: Radio,
    ) -> impl Future<Output = Result<Self::Created, RadioError>> + Send;

    /// The highest TX power a created radio allows on the channel at `frequency`: 05 §2.3's
    /// `card_max`, which the kernel reports already capped by the regdb (ADR-101, ADR-105).
    fn card_max(
        &self,
        radio: &Self::Created,
        frequency: Khz,
    ) -> impl Future<Output = Result<TxLevel, RadioError>> + Send;

    /// Moves a radio into its namespace.
    fn move_to(
        &self,
        radio: Placed<'_, Self::Created>,
    ) -> impl Future<Output = Result<(), RadioError>> + Send;

    /// Destroys every radio this port created, wherever it is: the undo of every
    /// [`Self::create`], one that failed half way too.
    fn destroy_all(self) -> impl Future<Output = Result<(), RadioError>> + Send;
}

/// A node's radios at its power-off during the play (ADR-108); its power-on makes them again with
/// [`Radios::create`] and [`Radios::move_to`], as the setup did.
pub(crate) trait RadioPower: Radios {
    /// Destroys the radios this port created for `node`, wherever they are, as a power-off does
    /// (ADR-108): a node's radios die with a socket of its own; then they can be created again.
    fn destroy(&self, node: NodeId) -> impl Future<Output = Result<(), RadioError>> + Send;
}

/// Named network namespaces, as the setup makes them and its teardown removes them.
pub(crate) trait Namespaces {
    /// Makes the namespace `new` names and holds it open: its [`NetnsFd`] is
    /// [`NewNetns::held`]'s. Only [`Self::add`] calls it, with the one [`NewNetns`] it makes.
    fn make(&mut self, new: NewNetns) -> impl Future<Output = Result<NetnsFd, NetnsError>> + Send;

    /// Creates a namespace and holds it open.
    fn add(&mut self, netns: Netns) -> impl Future<Output = Result<NetnsFd, NetnsError>> + Send {
        self.make(NewNetns(netns))
    }

    /// Removes a namespace [`Self::add`] made; the interfaces in it go with it.
    fn delete(&mut self, netns: NetnsFd) -> impl Future<Output = Result<(), NetnsError>> + Send;
}

/// The network namespaces an earlier run left, which `clean` removes.
pub(crate) trait LeftoverNamespaces {
    /// The namespaces of skein-sim's names that exist.
    fn list(&mut self) -> impl Future<Output = Result<Vec<Netns>, NetnsError>> + Send;

    /// Removes a namespace an earlier run left.
    fn delete_leftover(
        &mut self,
        netns: Netns,
    ) -> impl Future<Output = Result<(), NetnsError>> + Send;
}

/// A namespace [`Namespaces::make`] is to make, and the right to the one [`NetnsFd`] of it: only
/// [`Namespaces::add`] makes one, and [`Self::held`] takes it. So only the namespaces port's
/// adapter, `netns::NetnsFiles` on simhost, makes a [`NetnsFd`]; never `Clone`.
#[derive(Debug)]
pub(crate) struct NewNetns(Netns);

impl NewNetns {
    /// The namespace to make.
    #[must_use]
    pub(crate) const fn netns(&self) -> Netns {
        self.0
    }

    /// The namespace, made and open as `fd`.
    #[must_use]
    pub(crate) fn held(self, fd: OwnedFd) -> NetnsFd {
        NetnsFd {
            netns: self.0,
            fd: Arc::new(fd),
        }
    }
}

/// A network namespace this run made, held open: the proof that it exists, and the file descriptor
/// the kernel takes to move a radio or an interface into it, or to enter it. Only a
/// [`Namespaces::make`] makes one, from the [`NewNetns`] that [`Namespaces::add`] gives it, and
/// only [`Namespaces::delete`] takes it. Its descriptor is shared with its entrances
/// ([`Self::entrance`]), each of which holds the namespace too while it lives.
#[derive(Debug)]
pub(crate) struct NetnsFd {
    netns: Netns,
    fd: Arc<OwnedFd>,
}

impl NetnsFd {
    /// The namespace.
    #[must_use]
    pub(crate) const fn netns(&self) -> Netns {
        self.netns
    }

    /// A namespace that is not one, for the fakes: its descriptor is `/dev/null`'s.
    #[cfg(test)]
    pub(super) fn fake(netns: Netns) -> Self {
        let file = std::fs::File::open("/dev/null").expect("/dev/null");
        Self {
            netns,
            fd: Arc::new(file.into()),
        }
    }

    /// The way into this namespace for work on a thread of its own.
    #[must_use]
    pub(crate) fn entrance(&self) -> Entrance {
        Entrance {
            netns: self.netns,
            fd: Arc::clone(&self.fd),
        }
    }

    /// `what` in this namespace, if it is `what`'s own.
    ///
    /// # Errors
    /// [`Misplaced`] if `what` goes in another.
    pub(crate) fn place<T: InNetns>(&self, what: T) -> Result<Placed<'_, T>, Misplaced> {
        let own = what.netns();
        if own == self.netns {
            Ok(Placed { what, netns: self })
        } else {
            Err(Misplaced {
                own,
                given: self.netns,
            })
        }
    }
}

impl AsFd for NetnsFd {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// The way into one of the run's namespaces for work on a thread of its own, which the thread can
/// take with it: its [`NetnsFd`]'s descriptor, shared. Only [`NetnsFd::entrance`] makes one, so
/// work enters a namespace this run made and holds, never one found by its name. While it lives,
/// it holds the namespace, as a socket made there does.
#[derive(Debug, Clone)]
pub(crate) struct Entrance {
    netns: Netns,
    fd: Arc<OwnedFd>,
}

impl Entrance {
    /// The namespace.
    #[must_use]
    pub(crate) const fn netns(&self) -> Netns {
        self.netns
    }
}

impl AsFd for Entrance {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// The entrances of the namespaces of a testbed that is up, which its recorders take when they
/// start (ADR-110, ADR-111, ADR-132): only [`Self::of`] makes them, from the namespaces the setup
/// holds.
#[derive(Debug, Clone)]
pub(crate) struct Entrances(BTreeMap<Netns, Entrance>);

impl Entrances {
    /// The entrances of `namespaces`.
    #[must_use]
    pub(crate) fn of<'a>(namespaces: impl IntoIterator<Item = &'a NetnsFd>) -> Self {
        Self(
            namespaces
                .into_iter()
                .map(|held| (held.netns, held.entrance()))
                .collect(),
        )
    }

    /// The entrance of `netns`.
    ///
    /// # Errors
    /// [`NotHeld`] if the testbed holds no namespace `netns`.
    pub(crate) fn get(&self, netns: Netns) -> Result<&Entrance, NotHeld> {
        self.0.get(&netns).ok_or(NotHeld(netns))
    }
}

/// What goes in one of the run's network namespaces, which it names.
pub(crate) trait InNetns {
    /// The namespace it goes in.
    fn netns(&self) -> Netns;
}

impl<T: InNetns + ?Sized> InNetns for &T {
    fn netns(&self) -> Netns {
        T::netns(self)
    }
}

/// A radio goes in its node's namespace (ADR-093).
impl InNetns for Radio {
    fn netns(&self) -> Netns {
        Netns::Node(self.node())
    }
}

/// A veth end goes in the namespace it is created in.
impl InNetns for VethEnd {
    fn netns(&self) -> Netns {
        Self::netns(*self)
    }
}

/// A node's part of the testbed goes in the node's namespace, where its container runs.
impl InNetns for NodeBed {
    fn netns(&self) -> Netns {
        Self::netns(self)
    }
}

/// `what` with the namespace it goes in, held open: a port given one acts on `what` in its own
/// namespace and no other. Only [`NetnsFd::place`] pairs them, once it found that the two agree,
/// and a placed node gives its EUD port ([`Placed::eud_port`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Placed<'a, T> {
    what: T,
    netns: &'a NetnsFd,
}

impl<'a, T> Placed<'a, T> {
    /// What goes in the namespace.
    #[must_use]
    pub(crate) const fn get(&self) -> &T {
        &self.what
    }

    /// Its namespace.
    #[must_use]
    pub(crate) const fn netns(&self) -> &'a NetnsFd {
        self.netns
    }

    /// What goes in the namespace, and the namespace.
    #[must_use]
    pub(crate) fn into_parts(self) -> (T, &'a NetnsFd) {
        (self.what, self.netns)
    }
}

impl<'a> Placed<'a, &'a NodeBed> {
    /// The node's end of its EUD link, as made, if it has an EUD: in the node's namespace, as
    /// every node's end of its own link is (`NodeBed::eud_link`, `EudVeth::node_end`).
    #[must_use]
    pub(crate) fn eud_port(&self) -> Option<Placed<'a, VethEnd>> {
        self.what.eud_link().map(|link| Placed {
            what: link.node_end(),
            netns: self.netns,
        })
    }
}

/// A node's EUD link with the namespaces of its ends, each its own: only [`PlacedVeth::new`] makes
/// one, from the link.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlacedVeth<'a> {
    /// The node's end, then the EUD's.
    ends: [Placed<'a, VethEnd>; 2],
}

impl<'a> PlacedVeth<'a> {
    /// `link`, its node's end in `node` and its EUD's in `eud`.
    ///
    /// # Errors
    /// [`Misplaced`] for the first end whose namespace is not its own.
    pub(crate) fn new(
        link: EudVeth,
        node: &'a NetnsFd,
        eud: &'a NetnsFd,
    ) -> Result<Self, Misplaced> {
        let ends = [node.place(link.node_end())?, eud.place(link.eud_end())?];
        Ok(Self { ends })
    }

    /// The node whose link it is.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn node(&self) -> NodeId {
        match self.ends[0].what.netns() {
            Netns::Node(node) | Netns::Eud(node) => node,
        }
    }

    /// Its ends: the node's, then the EUD's.
    #[must_use]
    pub(crate) const fn ends(&self) -> [Placed<'a, VethEnd>; 2] {
        self.ends
    }
}

/// What goes in one network namespace was given another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("what goes in network namespace {own} was given {given}")]
pub struct Misplaced {
    /// Its own namespace.
    pub own: Netns,
    /// The namespace it was given.
    pub given: Netns,
}

/// Network interfaces (rtnetlink) as the setup makes them: the nodes' EUD links.
pub(crate) trait Links {
    /// Creates a node's EUD link: a veth pair, each end in its namespace.
    fn add_eud_link(
        &self,
        link: PlacedVeth<'_>,
    ) -> impl Future<Output = Result<(), LinkError>> + Send;
}

/// Network interfaces (rtnetlink) during the play: EUDs plugged in or out, and nodes' interfaces
/// and namespaces at their power-off; and every node's interfaces at the teardown
/// ([`Self::detach_node`], ADR-158). Its methods take `&self`, so the play clears a node's
/// namespace while it goes on (ADR-108 item 7).
pub(crate) trait LinkEvents {
    /// Brings a veth end that exists up or down, as [`VethEnd::state`] says, in its namespace: an
    /// EUD plugged in or out (`eud_attach`, `eud_detach`), a node's EUD port at its power-off.
    fn set_state(
        &self,
        end: Placed<'_, VethEnd>,
    ) -> impl Future<Output = Result<(), LinkError>> + Send;

    /// Takes every interface of a node's namespace, `node`, that has a master out of it, as a
    /// power-off does before its radios go, and the teardown for every node (ADR-158): the radios'
    /// interfaces out of `bat0`, found by their master, not their names. batman-adv, unlinking a
    /// radio's interface from `bat0` while hwsim unregisters it, takes a reference on it again (its
    /// wifi cache, on the unlink's `NETDEV_CHANGEUPPER`), which it drops only when the kernel
    /// repeats the unregistration a second later; out of `bat0` first, a radio goes in milliseconds
    /// (#540). An interface gone since the dump is skipped.
    fn detach_node(&self, node: &NetnsFd) -> impl Future<Output = Result<(), LinkError>> + Send;

    /// Returns a node's namespace to what the setup made in it, as a power-off leaves it
    /// (ADR-108): every interface removed but the loopback and the node's EUD port
    /// ([`Placed::eud_port`]), which goes down as made. Its radios, gone with their interfaces,
    /// are not this port's.
    fn clear_node(
        &self,
        node: Placed<'_, &NodeBed>,
    ) -> impl Future<Output = Result<(), LinkError>> + Send;
}

/// The medium between the radios, wmediumd (08 §2.3), as the setup starts it and its teardown stops
/// it.
pub(crate) trait Medium {
    /// A medium [`Self::start`] started, which [`Self::stop`] takes; its links are its [`Air`].
    type Started: Air + fmt::Debug + Send;

    /// Starts the medium with `config`. The watch completes if the medium stops before
    /// [`Self::stop`] stops it.
    fn start(
        &mut self,
        config: &WmediumdConfig,
    ) -> impl Future<Output = Result<(Self::Started, MediumWatch), MediumError>> + Send;

    /// Stops the medium and removes its configuration.
    fn stop(
        &mut self,
        started: Self::Started,
    ) -> impl Future<Output = Result<(), MediumError>> + Send;
}

/// The medium an earlier run left, which `clean` stops.
pub(crate) trait LeftoverMedium {
    /// Stops a medium an earlier run left running and removes its configuration.
    fn clean(&mut self) -> impl Future<Output = Result<MediumLeftover, MediumError>> + Send;
}

/// A started medium's links: the SNR of each direction between two radios (wmediumd's wserver
/// socket, 08 §2.3, ADR-105).
pub(crate) trait Air {
    /// Sets each direction's SNR, in order.
    fn set(
        &mut self,
        updates: &[SnrUpdate],
    ) -> impl Future<Output = Result<(), MediumError>> + Send;
}

/// Radar pulses on a radio (08 §2.2, T24): hwsim's `dfs_simulate_radar`, which makes the radio
/// report radar on the channel it operates on, as a detector would.
pub(crate) trait Radar {
    /// A radar pulse on `radio`'s channel.
    fn simulate_radar(
        &mut self,
        radio: Radio,
    ) -> impl Future<Output = Result<(), RadarError>> + Send;
}

/// The nodes' containers (ADR-098) as the setup prepares and boots them and its teardown removes
/// them; a power-on boots one again as the setup did. Its methods take `&self`, so the testbed
/// prepares, boots and removes every container at once.
pub(crate) trait Containers {
    /// A container [`Self::prepare`] wrote the files of: [`Self::boot`] boots it, and
    /// [`Self::remove`] takes it back.
    type Prepared: fmt::Debug + Send + Sync;

    /// Writes the container's files.
    fn prepare(
        &self,
        container: NodeContainer<'_>,
    ) -> impl Future<Output = Result<Self::Prepared, ContainerError>> + Send;

    /// Boots a prepared container and waits until it has booted.
    fn boot(
        &self,
        container: &Self::Prepared,
    ) -> impl Future<Output = Result<(), ContainerError>> + Send;

    /// Stops a prepared container, waits until it has stopped, then removes its files. A container
    /// that does not run is left as it is; one that does not stop keeps its files.
    fn remove(
        &self,
        container: Self::Prepared,
    ) -> impl Future<Output = Result<(), ContainerError>> + Send;
}

/// A node's container at its power events during the play (ADR-108), acting on what the setup
/// prepared; a power-on boots it with [`Containers::boot`], as the setup did.
pub(crate) trait ContainerPower: Containers {
    /// Shuts a booted container down, as `node_down` (ADR-108): its system's own shutdown, waited
    /// for. Its files stay, for its next boot.
    fn shut_down(
        &self,
        container: &Self::Prepared,
    ) -> impl Future<Output = Result<(), ContainerError>> + Send;

    /// Stops a container at once, as `crash` (ADR-108): every process killed, with no shutdown,
    /// and nothing restarting it. Its files stay, for its next boot.
    fn crash(
        &self,
        container: &Self::Prepared,
    ) -> impl Future<Output = Result<(), ContainerError>> + Send;
}

/// The containers an earlier run left, which `clean` removes. Its methods take `&self`, so `clean`
/// removes them all at once.
pub(crate) trait LeftoverContainers {
    /// The nodes whose containers' files exist: what an earlier run left.
    fn list(&self) -> impl Future<Output = Result<Vec<NodeId>, ContainerError>> + Send;

    /// Removes the container an earlier run left of `node`, as [`Containers::remove`] does.
    fn remove_leftover(
        &self,
        node: NodeId,
    ) -> impl Future<Output = Result<(), ContainerError>> + Send;
}

/// What an earlier run left of its medium, which `LeftoverMedium::clean` removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediumLeftover {
    /// Nothing.
    Nothing,
    /// A medium that ran: it was stopped, and its configuration removed.
    Running,
    /// A configuration, with no medium running: it was removed.
    Configuration,
}

/// Completes when the medium stops: [`MediumWatch::stopped`]. The other end, a [`MediumAlarm`],
/// tells it; so does dropping the alarm. Once it has, it stays stopped.
#[derive(Debug)]
#[must_use = "the watch is how a run learns that its medium stopped"]
pub(crate) struct MediumWatch(CancellationToken);

/// Tells a [`MediumWatch`] that its medium stopped: the guard of the watch's token, which cancels
/// it when dropped (ADR-157).
#[derive(Debug)]
pub(crate) struct MediumAlarm(DropGuard);

impl MediumWatch {
    /// A watch and its alarm.
    pub(crate) fn new() -> (MediumAlarm, Self) {
        let stopped = CancellationToken::new();
        (MediumAlarm(stopped.clone().drop_guard()), Self(stopped))
    }

    /// Waits until the medium stops; once it has, returns at once.
    pub(crate) async fn stopped(&self) {
        // Cancel-safe; completes at once on a token already cancelled (ADR-157).
        self.0.cancelled().await;
    }
}

impl MediumAlarm {
    /// The medium stopped.
    pub(crate) fn ring(self) {
        // Rung or dropped, the alarm means the same: the watch's token is cancelled.
        self.0.disarm().cancel();
    }
}

/// A file of the kernel's, of the namespaces', of the medium's or of the containers' that could not
/// be used: what was being done, with which file, and why.
#[derive(Debug, Error)]
#[error("{action} {}", path.display())]
pub struct FileError {
    /// What was being done.
    pub(crate) action: FileAction,
    /// The file.
    pub(crate) path: PathBuf,
    /// Why it failed.
    #[source]
    pub(crate) source: io::Error,
}

impl FileError {
    /// The error of `action` on the file `path`.
    pub(crate) fn new(action: FileAction, path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self {
            action,
            path: path.into(),
            source,
        }
    }
}

/// Why the radios port failed: hwsim's and nl80211's requests, and the radios' sysfs files.
#[derive(Debug, Error)]
pub enum RadioError {
    /// A netlink request failed, or its socket could not be opened: its message and its source are
    /// the netlink error's own.
    #[error(transparent)]
    Netlink(#[from] NetlinkError),
    /// A radio's file in sysfs could not be read.
    #[error(transparent)]
    File(#[from] FileError),
    /// A radio's wiphy index, as sysfs gives it, is not a number.
    #[error("{} holds {text:?}, not a wiphy index", path.display())]
    WiphyIndex {
        /// The file.
        path: PathBuf,
        /// What it holds.
        text: String,
        /// Why it is not a number.
        #[source]
        source: ParseIntError,
    },
    /// A radio reports no TX power for a channel.
    #[error("radio {radio} reports no TX power on {frequency} MHz")]
    NoCardMax {
        /// The radio.
        radio: Radio,
        /// The channel's centre.
        frequency: Khz,
        /// Why its wiphy dump gives none.
        #[source]
        reason: NoChannelMax,
    },
    /// The radio's name is taken, and the kernel gave the new radio a name of its own (cfg80211
    /// does so without an error).
    #[error("the name {0} is taken")]
    NameTaken(Radio),
    /// The task doing the work failed (it panicked, or the runtime is shutting down).
    #[error("the task doing it failed")]
    Task(#[from] JoinError),
}

impl RadioError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Netlink(e) => e.kind(),
            Self::File(_) => "io",
            Self::WiphyIndex { .. } => "wiphy-index",
            Self::NoCardMax { .. } => "no-card-max",
            Self::NameTaken(_) => "name-taken",
            Self::Task(_) => "task",
        }
    }
}

/// Why work on a thread of its own, which a namespace is made or entered on, did not run to its
/// end.
#[derive(Debug, Error)]
pub enum ThreadError {
    /// The thread could not be started.
    #[error("starting a thread of its own")]
    Start(#[source] io::Error),
    /// The task doing the work failed (it panicked, or the runtime is shutting down).
    #[error("the task doing it failed")]
    Task(#[from] JoinError),
}

impl ThreadError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Start(_) => "thread",
            Self::Task(_) => "task",
        }
    }
}

/// Why the namespaces port failed: a namespace's file, or the directory of them, or the thread a
/// namespace is made on.
#[derive(Debug, Error)]
pub enum NetnsError {
    /// A namespace's file, or the directory of them, could not be used.
    #[error(transparent)]
    File(#[from] FileError),
    /// The thread that makes a namespace, or the task that removes or lists them, failed.
    #[error(transparent)]
    Thread(#[from] ThreadError),
}

impl NetnsError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::File(_) => "io",
            Self::Thread(e) => e.kind(),
        }
    }
}

/// The failure of the blocking task the namespaces port's work runs on (`fs::blocking`).
impl From<JoinError> for NetnsError {
    fn from(e: JoinError) -> Self {
        Self::Thread(e.into())
    }
}

/// The testbed holds no network namespace of this name: an event or a flow names a node it lacks,
/// or an EUD its node lacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the testbed holds no network namespace {0}")]
pub struct NotHeld(pub Netns);

impl NotHeld {
    /// Stable, low-cardinality label for logs and metrics.
    #[expect(
        clippy::unused_self,
        reason = "read as every other error's label is; a namespace not held has one"
    )]
    #[must_use]
    pub(crate) const fn kind(self) -> &'static str {
        "netns-not-held"
    }
}

/// Why work could not run in a namespace the testbed holds (`netns::in_netns`): its thread could
/// not enter the namespace, or could not run.
#[derive(Debug, Error)]
pub enum EnterError {
    /// The thread could not enter the namespace.
    #[error("entering network namespace {netns}")]
    Enter {
        /// The namespace.
        netns: Netns,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The thread could not be started, or the task that waits for it failed.
    #[error(transparent)]
    Thread(#[from] ThreadError),
}

impl EnterError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Enter { .. } => "enter-namespace",
            Self::Thread(e) => e.kind(),
        }
    }
}

/// Why the links port failed: rtnetlink's requests, from simhost's namespace or a node's.
#[derive(Debug, Error)]
pub enum LinkError {
    /// An rtnetlink request failed, or its socket could not be opened.
    #[error(transparent)]
    Netlink(#[from] NetlinkError),
    /// The namespace the socket is opened in could not be entered.
    #[error(transparent)]
    Enter(#[from] EnterError),
}

impl LinkError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Netlink(e) => e.kind(),
            Self::Enter(e) => e.kind(),
        }
    }
}

/// Why the medium failed: wmediumd's unit, its configuration, and its wserver socket.
#[derive(Debug, Error)]
pub enum MediumError {
    /// systemd did not do what it was asked. Boxed, as [`NetlinkError::Nl80211`] is (96 bytes
    /// since it holds the unit's name, measured 2026-12-30).
    #[error("systemd")]
    Systemd(#[source] Box<SystemdError>),
    /// wmediumd runs when it should be stopped: something other than skein-sim started it.
    #[error("{0} is already running")]
    AlreadyRunning(Unit),
    /// wmediumd's configuration, or its socket, could not be used.
    #[error(transparent)]
    File(#[from] FileError),
    /// wmediumd did not take a link's SNR.
    #[error("setting a link's SNR in wmediumd")]
    Wserver(#[from] WserverError),
    /// The task doing the work failed (it panicked, or the runtime is shutting down).
    #[error("the task doing it failed")]
    Task(#[from] JoinError),
}

impl MediumError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Systemd(e) => e.kind(),
            Self::AlreadyRunning(_) => "already-running",
            Self::File(_) => "io",
            Self::Wserver(e) => e.kind(),
            Self::Task(_) => "task",
        }
    }
}

impl From<SystemdError> for MediumError {
    fn from(e: SystemdError) -> Self {
        Self::Systemd(Box::new(e))
    }
}

/// Why the containers port failed: their units, and their files.
#[derive(Debug, Error)]
pub enum ContainerError {
    /// systemd did not do what it was asked, boxed as [`MediumError::Systemd`] is.
    #[error("systemd")]
    Systemd(#[source] Box<SystemdError>),
    /// A container's files could not be used.
    #[error(transparent)]
    File(#[from] FileError),
    /// The task doing the work failed (it panicked, or the runtime is shutting down).
    #[error("the task doing it failed")]
    Task(#[from] JoinError),
}

impl ContainerError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Systemd(e) => e.kind(),
            Self::File(_) => "io",
            Self::Task(_) => "task",
        }
    }
}

impl From<SystemdError> for ContainerError {
    fn from(e: SystemdError) -> Self {
        Self::Systemd(Box::new(e))
    }
}

/// Why a radar pulse could not be simulated: hwsim's debugfs file.
#[derive(Debug, Error)]
pub enum RadarError {
    /// The radio's `dfs_simulate_radar` file could not be written.
    #[error(transparent)]
    File(#[from] FileError),
    /// The task doing the work failed (it panicked, or the runtime is shutting down).
    #[error("the task doing it failed")]
    Task(#[from] JoinError),
}

impl RadarError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::File(_) => "io",
            Self::Task(_) => "task",
        }
    }
}

/// Why a step of the setup, of the play or of the removal failed at a port: its family's error, as
/// it is, or what was given it in the wrong namespace.
#[derive(Debug, Error)]
pub enum PortError {
    /// The radios port's.
    #[error(transparent)]
    Radio(#[from] RadioError),
    /// The namespaces port's.
    #[error(transparent)]
    Netns(#[from] NetnsError),
    /// The links port's.
    #[error(transparent)]
    Link(#[from] LinkError),
    /// The medium's.
    #[error(transparent)]
    Medium(#[from] MediumError),
    /// The containers port's.
    #[error(transparent)]
    Container(#[from] ContainerError),
    /// The radar's.
    #[error(transparent)]
    Radar(#[from] RadarError),
    /// What a port would act on is not in the namespace it was given.
    #[error("the wrong network namespace")]
    Misplaced(#[from] Misplaced),
}

impl PortError {
    /// Stable, low-cardinality label for logs and metrics: its family's.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Radio(e) => e.kind(),
            Self::Netns(e) => e.kind(),
            Self::Link(e) => e.kind(),
            Self::Medium(e) => e.kind(),
            Self::Container(e) => e.kind(),
            Self::Radar(e) => e.kind(),
            Self::Misplaced(_) => "misplaced",
        }
    }
}

/// What was being done with a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(strum::VariantArray))]
pub enum FileAction {
    /// Reading it.
    Read,
    /// Writing it.
    Write,
    /// Creating it, or a directory.
    Create,
    /// Opening it.
    Open,
    /// Removing it, or a directory.
    Remove,
    /// Listing a directory.
    List,
    /// Connecting to a socket.
    Connect,
    /// Making a directory a shared mount point.
    Share,
    /// Mounting a new network namespace on it.
    MountNamespace,
    /// Clearing a directory's immutable flag.
    ClearImmutable,
}

impl fmt::Display for FileAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Read => "reading",
            Self::Write => "writing",
            Self::Create => "creating",
            Self::Open => "opening",
            Self::Remove => "removing",
            Self::List => "listing",
            Self::Connect => "connecting to",
            Self::Share => "making a shared mount point of",
            Self::MountNamespace => "mounting a new network namespace on",
            Self::ClearImmutable => "clearing the immutable flag of",
        })
    }
}

#[cfg(test)]
mod tests;
