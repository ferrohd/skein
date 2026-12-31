// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The systems the testbed drives, one trait per system and consumer (AGENTS.md: external systems
//! behind ports): hwsim and nl80211 for radios, the namespace files for network namespaces,
//! rtnetlink for links, wmediumd for the medium and, once started, its links' SNRs ([`Air`]), NixOS's
//! containers for the nodes, hwsim's debugfs for radar ([`Radar`]), and sockets in the namespaces
//! for the flows ([`Sockets`]). A port with one consumer and one adapter, both in one module, lives
//! there: the EUDs' announcements with their nodes' translation tables (`announce::Announcements`).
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

use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::num::ParseIntError;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::PathBuf;
use std::sync::Arc;

use skein_common::identity::NodeId;
use skein_common::regulatory::Khz;
use skein_common::tx_power::TxLevel;
use skein_systemd::SystemdError;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::sync::{CancellationToken, DropGuard};

use super::netlink::NetlinkError;
use super::plan::{EudVeth, Netns, NodeBed, NodeContainer, Radio, VethEnd};
use super::traffic::{Endpoint, Marking, Membership};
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
    fn create(&self, radio: Radio)
    -> impl Future<Output = Result<Self::Created, PortError>> + Send;

    /// The highest TX power a created radio allows on the channel at `frequency`: 05 §2.3's
    /// `card_max`, which the kernel reports already capped by the regdb (ADR-101, ADR-105).
    fn card_max(
        &self,
        radio: &Self::Created,
        frequency: Khz,
    ) -> impl Future<Output = Result<TxLevel, PortError>> + Send;

    /// Moves a radio into its namespace.
    fn move_to(
        &self,
        radio: Placed<'_, Self::Created>,
    ) -> impl Future<Output = Result<(), PortError>> + Send;

    /// Destroys every radio this port created, wherever it is: the undo of every
    /// [`Self::create`], one that failed half way too.
    fn destroy_all(self) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// A node's radios at its power-off during the play (ADR-108); its power-on makes them again with
/// [`Radios::create`] and [`Radios::move_to`], as the setup did.
pub(crate) trait RadioPower: Radios {
    /// Destroys the radios this port created for `node`, wherever they are, as a power-off does
    /// (ADR-108): a node's radios die with a socket of its own; then they can be created again.
    fn destroy(&self, node: NodeId) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// Named network namespaces, as the setup makes them and its teardown removes them.
pub(crate) trait Namespaces {
    /// Makes the namespace `new` names and holds it open: its [`NetnsFd`] is
    /// [`NewNetns::held`]'s. Only [`Self::add`] calls it, with the one [`NewNetns`] it makes.
    fn make(&mut self, new: NewNetns) -> impl Future<Output = Result<NetnsFd, PortError>> + Send;

    /// Creates a namespace and holds it open.
    fn add(&mut self, netns: Netns) -> impl Future<Output = Result<NetnsFd, PortError>> + Send {
        self.make(NewNetns(netns))
    }

    /// Removes a namespace [`Self::add`] made; the interfaces in it go with it.
    fn delete(&mut self, netns: NetnsFd) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// The network namespaces an earlier run left, which `clean` removes.
pub(crate) trait LeftoverNamespaces {
    /// The namespaces of skein-sim's names that exist.
    fn list(&mut self) -> impl Future<Output = Result<Vec<Netns>, PortError>> + Send;

    /// Removes a namespace an earlier run left.
    fn delete_leftover(
        &mut self,
        netns: Netns,
    ) -> impl Future<Output = Result<(), PortError>> + Send;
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
    pub(crate) fn of(namespaces: &[NetnsFd]) -> Self {
        Self(
            namespaces
                .iter()
                .map(|held| (held.netns, held.entrance()))
                .collect(),
        )
    }

    /// The entrance of `netns`.
    ///
    /// # Errors
    /// [`PortError::NotHeld`] if the testbed holds no namespace `netns`.
    pub(crate) fn get(&self, netns: Netns) -> Result<&Entrance, PortError> {
        self.0.get(&netns).ok_or(PortError::NotHeld(netns))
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
/// namespace and no other. Only [`NetnsFd::place`] and [`place_among`] pair them, once they found
/// that the two agree, and a placed node gives its EUD port ([`Placed::eud_port`]).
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

/// `what` in its own namespace among `namespaces`, if the run holds it.
pub(crate) fn place_among<T: InNetns>(namespaces: &[NetnsFd], what: T) -> Option<Placed<'_, T>> {
    let own = what.netns();
    let netns = namespaces.iter().find(|held| held.netns == own)?;
    Some(Placed { what, netns })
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
    ) -> impl Future<Output = Result<(), PortError>> + Send;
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
    ) -> impl Future<Output = Result<(), PortError>> + Send;

    /// Takes every interface of a node's namespace, `node`, that has a master out of it, as a
    /// power-off does before its radios go, and the teardown for every node (ADR-158): the radios'
    /// interfaces out of `bat0`, found by their master, not their names. batman-adv, unlinking a
    /// radio's interface from `bat0` while hwsim unregisters it, takes a reference on it again (its
    /// wifi cache, on the unlink's `NETDEV_CHANGEUPPER`), which it drops only when the kernel
    /// repeats the unregistration a second later; out of `bat0` first, a radio goes in milliseconds
    /// (#540). An interface gone since the dump is skipped.
    fn detach_node(&self, node: &NetnsFd) -> impl Future<Output = Result<(), PortError>> + Send;

    /// Returns a node's namespace to what the setup made in it, as a power-off leaves it
    /// (ADR-108): every interface removed but the loopback and the node's EUD port
    /// ([`Placed::eud_port`]), which goes down as made. Its radios, gone with their interfaces,
    /// are not this port's.
    fn clear_node(
        &self,
        node: Placed<'_, &NodeBed>,
    ) -> impl Future<Output = Result<(), PortError>> + Send;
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
    ) -> impl Future<Output = Result<(Self::Started, MediumWatch), PortError>> + Send;

    /// Stops the medium and removes its configuration.
    fn stop(
        &mut self,
        started: Self::Started,
    ) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// The medium an earlier run left, which `clean` stops.
pub(crate) trait LeftoverMedium {
    /// Stops a medium an earlier run left running and removes its configuration.
    fn clean(&mut self) -> impl Future<Output = Result<MediumLeftover, PortError>> + Send;
}

/// A started medium's links: the SNR of each direction between two radios (wmediumd's wserver
/// socket, 08 §2.3, ADR-105).
pub(crate) trait Air {
    /// Sets each direction's SNR, in order.
    fn set(&mut self, updates: &[SnrUpdate]) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// Radar pulses on a radio (08 §2.2, T24): hwsim's `dfs_simulate_radar`, which makes the radio
/// report radar on the channel it operates on, as a detector would.
pub(crate) trait Radar {
    /// A radar pulse on `radio`'s channel.
    fn simulate_radar(
        &mut self,
        radio: Radio,
    ) -> impl Future<Output = Result<(), PortError>> + Send;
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
    ) -> impl Future<Output = Result<Self::Prepared, PortError>> + Send;

    /// Boots a prepared container and waits until it has booted.
    fn boot(
        &self,
        container: &Self::Prepared,
    ) -> impl Future<Output = Result<(), PortError>> + Send;

    /// Stops a prepared container, waits until it has stopped, then removes its files. A container
    /// that does not run is left as it is; one that does not stop keeps its files.
    fn remove(
        &self,
        container: Self::Prepared,
    ) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// A node's container at its power events during the play (ADR-108), acting on what the setup
/// prepared; a power-on boots it with [`Containers::boot`], as the setup did.
pub(crate) trait ContainerPower: Containers {
    /// Shuts a booted container down, as `node_down` (ADR-108): its system's own shutdown, waited
    /// for. Its files stay, for its next boot.
    fn shut_down(
        &self,
        container: &Self::Prepared,
    ) -> impl Future<Output = Result<(), PortError>> + Send;

    /// Stops a container at once, as `crash` (ADR-108): every process killed, with no shutdown,
    /// and nothing restarting it. Its files stay, for its next boot.
    fn crash(
        &self,
        container: &Self::Prepared,
    ) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// The containers an earlier run left, which `clean` removes. Its methods take `&self`, so `clean`
/// removes them all at once.
pub(crate) trait LeftoverContainers {
    /// The nodes whose containers' files exist: what an earlier run left.
    fn list(&self) -> impl Future<Output = Result<Vec<NodeId>, PortError>> + Send;

    /// Removes the container an earlier run left of `node`, as [`Containers::remove`] does.
    fn remove_leftover(&self, node: NodeId) -> impl Future<Output = Result<(), PortError>> + Send;
}

/// Sockets in the run's namespaces, for its flows (ADR-110). Each is made in its endpoint's
/// namespace and stays there; it is bound to the endpoint's address and a port of the kernel's
/// choosing, which the flow's other end is told, or, receiving a multicast group's datagrams, to
/// the group (ADR-121). A broadcast goes to the sender's own port at the mesh subnet's broadcast
/// address, whose receivers take it on any port (ADR-140). A TCP client's socket is not bound: it
/// takes its port and address at `connect()`, as a phone's app does (ADR-167).
pub(crate) trait Sockets {
    /// A UDP socket.
    type Datagram: Datagram + Send + Sync;
    /// A receiver of a multicast group's datagrams, or of the mesh subnet's broadcasts.
    type Group: Group + Send + Sync;
    /// A TCP listener.
    type Listener: Listener<Stream = Self::Stream> + Send + Sync;
    /// A TCP connection.
    type Stream: Connection;

    /// A UDP socket at `at`.
    fn datagram(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<Self::Datagram, PortError>> + Send;

    /// A UDP socket at `at` that sends to multicast groups: out of `at`'s address, with TTL 1 and
    /// no loopback, its packets marked `marking`.
    fn multicast(
        &self,
        at: Endpoint,
        marking: Marking,
    ) -> impl Future<Output = Result<Self::Datagram, PortError>> + Send;

    /// A receiver at `at` of the datagrams to `group`: one that joins it on `at`'s address, or one
    /// that never does and reads what reaches `at`'s namespace (`membership`).
    fn group(
        &self,
        at: Endpoint,
        group: SocketAddrV4,
        membership: Membership,
    ) -> impl Future<Output = Result<Self::Group, PortError>> + Send;

    /// A UDP socket at `at` that may send to the mesh subnet's broadcast address (`SO_BROADCAST`),
    /// unmarked (ADR-140).
    fn broadcast_sender(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<Self::Datagram, PortError>> + Send;

    /// A receiver at `at` of the datagrams to the mesh subnet's broadcast address, on any port: it
    /// reads what reaches `at`'s namespace (ADR-140).
    fn broadcast_receiver(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<Self::Group, PortError>> + Send;

    /// A TCP listener at `at`.
    fn listen(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<Self::Listener, PortError>> + Send;

    /// A TCP connection from `from`'s namespace to `to`, from a port the kernel picks at
    /// `connect()` and `from`'s address, which the route picks (ADR-167). Its error is the
    /// network's (no route yet, refused, reset), which a flow retries; a socket that cannot be made
    /// at all is one too.
    fn connect(
        &self,
        from: Endpoint,
        to: SocketAddrV4,
    ) -> impl Future<Output = io::Result<Self::Stream>> + Send;
}

/// A UDP socket of [`Sockets`].
pub(crate) trait Datagram {
    /// The port it is bound to.
    fn port(&self) -> u16;

    /// Sends `payload` to `to`; the error is the network's (no route, interface down).
    fn send_to(
        &self,
        payload: &[u8],
        to: SocketAddrV4,
    ) -> impl Future<Output = io::Result<()>> + Send;

    /// Waits for a datagram and puts it in `buffer`; its length.
    fn recv(&self, buffer: &mut [u8]) -> impl Future<Output = io::Result<usize>> + Send;
}

/// A receiver of a multicast group's datagrams, or of the mesh subnet's broadcasts, of
/// [`Sockets`].
pub(crate) trait Group {
    /// Waits for a datagram to the group, or to the broadcast address, from an address other than
    /// its own, and puts its payload in `buffer`; its length and its source.
    fn recv_from(
        &self,
        buffer: &mut [u8],
    ) -> impl Future<Output = io::Result<(usize, Ipv4Addr)>> + Send;
}

/// A TCP connection of [`Sockets`].
pub(crate) trait Connection: AsyncRead + AsyncWrite + Unpin + Send {
    /// The largest segment it sends now (`TCP_MAXSEG`): its MSS less the options each segment
    /// carries, lowered if path MTU discovery lowered it; `None` if the kernel does not say.
    fn max_segment(&self) -> Option<u16>;
}

/// A TCP listener of [`Sockets`].
pub(crate) trait Listener {
    /// The connections it takes.
    type Stream;

    /// The port it is bound to.
    fn port(&self) -> u16;

    /// Waits for a connection.
    fn accept(&self) -> impl Future<Output = io::Result<Self::Stream>> + Send;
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

/// Why a port could not do what it was asked.
#[derive(Debug, Error)]
pub enum PortError {
    /// A netlink request failed, or its socket could not be opened: its message and its source are
    /// the netlink error's own.
    #[error(transparent)]
    Netlink(#[from] NetlinkError),
    /// A file of the kernel's, of the namespaces' or of the containers' could not be used.
    #[error("{action} {}", path.display())]
    File {
        /// What was being done.
        action: FileAction,
        /// The file.
        path: PathBuf,
        /// Why it failed.
        #[source]
        source: io::Error,
    },
    /// The testbed holds no such namespace to enter.
    #[error("the testbed holds no network namespace {0}")]
    NotHeld(Netns),
    /// A thread could not enter a namespace this run made.
    #[error("entering network namespace {netns}")]
    Enter {
        /// The namespace.
        netns: Netns,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A thread for work in a namespace could not be started.
    #[error("starting a thread of its own")]
    Thread(#[source] io::Error),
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
    },
    /// wmediumd did not take a link's SNR.
    #[error("setting a link's SNR in wmediumd")]
    Wserver(#[from] WserverError),
    /// The task doing the work failed (it panicked, or the runtime is shutting down).
    #[error("the task doing it failed")]
    Task(#[from] tokio::task::JoinError),
    /// The radio's name is taken, and the kernel gave the new radio a name of its own (cfg80211
    /// does so without an error).
    #[error("the name {0} is taken")]
    NameTaken(Radio),
    /// systemd did not do what it was asked. Boxed, as [`NetlinkError::Nl80211`] is (96 bytes
    /// since it holds the unit's name, measured 2026-12-30).
    #[error("systemd")]
    Systemd(#[source] Box<SystemdError>),
    /// A unit that should be stopped runs: something other than skein-sim started it.
    #[error("{0} is already running")]
    AlreadyRunning(Unit),
    /// A flow's socket could not be made or bound at its endpoint.
    #[error("a socket for a flow at {0}")]
    FlowSocket(Endpoint, #[source] io::Error),
    /// A node's EUD could not announce itself (ADR-132).
    #[error("node {0}'s EUD announcing itself")]
    Announce(NodeId, #[source] io::Error),
    /// What the port would act on is not in the namespace it was given.
    #[error("the wrong network namespace")]
    Misplaced(#[from] Misplaced),
}

impl PortError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Netlink(e) => e.kind(),
            Self::File { .. } => "io",
            Self::NotHeld(_) => "netns-not-held",
            Self::Enter { .. } => "enter-namespace",
            Self::Thread(_) => "thread",
            Self::WiphyIndex { .. } => "wiphy-index",
            Self::NoCardMax { .. } => "no-card-max",
            Self::Wserver(e) => e.kind(),
            Self::Task(_) => "task",
            Self::NameTaken(_) => "name-taken",
            Self::Systemd(e) => e.kind(),
            Self::AlreadyRunning(_) => "already-running",
            Self::FlowSocket(..) => "flow-socket",
            Self::Announce(..) => "announce",
            Self::Misplaced(_) => "misplaced",
        }
    }

    /// The error of `action` on the file `path`.
    pub(super) fn file(action: FileAction, path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::File {
            action,
            path: path.into(),
            source,
        }
    }
}

impl From<SystemdError> for PortError {
    fn from(e: SystemdError) -> Self {
        Self::Systemd(Box::new(e))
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
mod tests {
    use rstest::rstest;
    use skein_common::testing::node_id;
    use skein_sim_model::scenario::EudLink;
    use strum::VariantArray as _;

    use super::*;
    use crate::testbed::netlink::NetlinkSocket;
    use crate::testbed::plan::{LinkState, NODE_EUD_PORT, Plan};

    /// Node 1 with an attached EUD, node 4 without one.
    fn plan() -> Plan {
        Plan::of_nodes([(node_id(1), Some(EudLink::Attached)), (node_id(4), None)])
    }

    /// Node 1's namespace.
    const OWN: Netns = Netns::Node(node_id(1));
    /// Node 1's EUD's namespace.
    const EUD: Netns = Netns::Eud(node_id(1));

    /// Node 1's EUD link in [`plan`].
    fn link() -> EudVeth {
        plan().nodes()[0].eud_link().expect("node 1 has an EUD")
    }

    /// What goes in `own` refused in `given`.
    const fn misplaced(own: Netns, given: Netns) -> Result<(), Misplaced> {
        Err(Misplaced { own, given })
    }

    #[rstest]
    #[case::node_1s_eud_port_in_its_namespace(OWN, link().node_end(), Ok(()))]
    #[case::the_euds_end_in_the_euds_namespace(EUD, link().eud_end(), Ok(()))]
    #[case::the_euds_end_in_node_1s_namespace(OWN, link().eud_end(), misplaced(EUD, OWN))]
    #[case::node_1s_eud_port_in_the_euds_namespace(EUD, link().node_end(), misplaced(OWN, EUD))]
    #[case::node_1s_mesh5_radio_in_its_namespace(OWN, plan().nodes()[0].radios()[1], Ok(()))]
    #[case::node_1s_mesh24_radio_in_its_euds_namespace(
        EUD,
        plan().nodes()[0].radios()[0],
        misplaced(OWN, EUD)
    )]
    #[case::node_4s_radio_in_node_1s_namespace(
        OWN,
        plan().nodes()[1].radios()[0],
        misplaced(Netns::Node(node_id(4)), OWN)
    )]
    #[case::node_1_in_its_namespace(OWN, plan().nodes()[0].clone(), Ok(()))]
    #[case::node_4_in_node_1s_namespace(
        OWN,
        plan().nodes()[1].clone(),
        misplaced(Netns::Node(node_id(4)), OWN)
    )]
    fn what_goes_in_a_namespace_is_placed_only_in_its_own(
        #[case] given: Netns,
        #[case] what: impl InNetns,
        #[case] expected: Result<(), Misplaced>,
    ) {
        assert_eq!(NetnsFd::fake(given).place(what).map(drop), expected);
    }

    #[test]
    fn an_eud_link_with_each_end_in_its_own_namespace_is_placed() {
        let link = EudVeth::new(node_id(1), EudLink::Attached);
        let (own, eud) = (Netns::Node(node_id(1)), Netns::Eud(node_id(1)));
        let (own_fd, eud_fd) = (NetnsFd::fake(own), NetnsFd::fake(eud));
        let placed = PlacedVeth::new(link, &own_fd, &eud_fd).expect("each end in its own");
        let ends = placed
            .ends()
            .map(|end| (end.get().netns(), end.netns().netns()));
        assert_eq!(ends, [(own, own), (eud, eud)]);
        assert_eq!(placed.node(), node_id(1));
    }

    #[rstest]
    #[case::swapped(EUD, OWN, (OWN, EUD))]
    #[case::another_nodes_eud(OWN, Netns::Eud(node_id(4)), (EUD, Netns::Eud(node_id(4))))]
    fn an_eud_link_is_placed_only_with_each_end_in_its_own_namespace(
        #[case] node: Netns,
        #[case] eud: Netns,
        #[case] expected: (Netns, Netns),
    ) {
        let link = EudVeth::new(node_id(1), EudLink::Attached);
        let (node_fd, eud_fd) = (NetnsFd::fake(node), NetnsFd::fake(eud));
        let (own, given) = expected;
        assert_eq!(
            PlacedVeth::new(link, &node_fd, &eud_fd).map(drop),
            Err(Misplaced { own, given })
        );
    }

    #[rstest]
    #[case::node_1s_euds_end(
        EudVeth::new(node_id(1), EudLink::Detached).eud_end(),
        Some(Netns::Eud(node_id(1)))
    )]
    #[case::node_4s_eud_port(
        EudVeth::new(node_id(4), EudLink::Attached).node_end(),
        Some(Netns::Node(node_id(4)))
    )]
    #[case::node_4s_euds_end_in_no_namespace_held(
        EudVeth::new(node_id(4), EudLink::Attached).eud_end(),
        None
    )]
    fn what_goes_in_a_namespace_is_found_in_its_own_among_those_held_or_nowhere(
        #[case] end: VethEnd,
        #[case] expected: Option<Netns>,
    ) {
        let held: Vec<NetnsFd> = [
            Netns::Node(node_id(1)),
            Netns::Eud(node_id(1)),
            Netns::Node(node_id(4)),
        ]
        .into_iter()
        .map(NetnsFd::fake)
        .collect();
        let found = |end: VethEnd| place_among(&held, end).map(|end| end.netns().netns());
        assert_eq!(found(end), expected);
    }

    #[test]
    fn a_placed_node_gives_its_eud_port_in_its_namespace_down_and_none_without_an_eud() {
        let plan = plan();
        let [one, four] = [&plan.nodes()[0], &plan.nodes()[1]];
        let own_fd = NetnsFd::fake(Netns::Node(node_id(1)));
        let port = own_fd
            .place(one)
            .expect("its own")
            .eud_port()
            .expect("node 1 has an EUD");
        assert_eq!(
            (port.get().name(), port.get().state()),
            (NODE_EUD_PORT, LinkState::Down)
        );
        assert_eq!(port.get().netns(), port.netns().netns());
        let fd4 = NetnsFd::fake(Netns::Node(node_id(4)));
        assert!(fd4.place(four).expect("its own").eud_port().is_none());
    }

    #[rstest]
    #[case::rung(MediumAlarm::ring)]
    #[case::dropped(drop)]
    #[tokio::test]
    async fn a_medium_that_stopped_stays_stopped_however_often_it_is_asked(
        #[case] end: fn(MediumAlarm),
    ) {
        let (alarm, watch) = MediumWatch::new();
        end(alarm);
        for _ in 0..3 {
            watch.stopped().await;
        }
        assert!(watch.0.is_cancelled(), "the watch stays stopped");
    }

    #[test]
    fn a_file_error_says_what_was_done_with_which_file() {
        let error = PortError::file(
            FileAction::ClearImmutable,
            "/var/lib/nixos-containers/skein-3/var/empty",
            io::Error::from(io::ErrorKind::PermissionDenied),
        );
        assert_eq!(
            error.to_string(),
            "clearing the immutable flag of /var/lib/nixos-containers/skein-3/var/empty"
        );
        assert_eq!(error.kind(), "io");
        // A netlink error is the port's error as it is: its message, and its label.
        let socket = PortError::from(NetlinkError::Socket(
            NetlinkSocket::Generic,
            io::Error::other("no"),
        ));
        assert_eq!(socket.to_string(), "opening a generic netlink socket");
        let generic = PortError::from(NetlinkError::GenericSocket(
            genetlink::GenetlinkError::NoMessageReceived,
        ));
        assert_eq!(generic.to_string(), "opening a generic netlink socket");
        assert_eq!(generic.kind(), "socket");
    }

    #[test]
    fn every_file_action_reads_as_the_errors_name_it() {
        // Every variant, each text from a match without a `_` arm: a new variant does not
        // compile here until its text is pinned.
        for &action in FileAction::VARIANTS {
            let text = match action {
                FileAction::Read => "reading",
                FileAction::Write => "writing",
                FileAction::Create => "creating",
                FileAction::Open => "opening",
                FileAction::Remove => "removing",
                FileAction::List => "listing",
                FileAction::Connect => "connecting to",
                FileAction::Share => "making a shared mount point of",
                FileAction::MountNamespace => "mounting a new network namespace on",
                FileAction::ClearImmutable => "clearing the immutable flag of",
            };
            assert_eq!(action.to_string(), text, "{action:?}");
        }
    }
}
