// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The systems the testbed drives, one trait per system and consumer (AGENTS.md: external systems
//! behind ports): hwsim and nl80211 for radios, the namespace files for network namespaces,
//! rtnetlink for links, wmediumd for the medium and, once started, its links' SNRs ([`Air`]), NixOS's
//! containers for the nodes, hwsim's debugfs for radar ([`Radar`]), sockets in the namespaces
//! for the flows ([`Sockets`]), and the EUDs' announcements with their nodes' translation tables
//! ([`Announcements`]).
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

use std::fmt;
use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::num::ParseIntError;
use std::path::PathBuf;

use skein_common::identity::NodeId;
use skein_common::regulatory::Khz;
use skein_common::tx_power::TxLevel;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::sync::{CancellationToken, DropGuard};

use super::announce::AnnounceProblem;
use super::netns::{InNetns, Misplaced, NetnsFd, Placed, PlacedVeth};
use super::plan::{EudVeth, Netns, NodeBed, NodeContainer, Radio, VethEnd};
use super::systemd::SystemdError;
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
    /// Creates a namespace and holds it open.
    fn add(&mut self, netns: Netns) -> impl Future<Output = Result<NetnsFd, PortError>> + Send;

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

/// The EUDs announcing themselves (ADR-132): a gratuitous ARP reply from an EUD's end, in its
/// namespace, and whether its node's batman-adv translation table holds it.
pub(crate) trait Announcements {
    /// Whether the translation table of `eud`'s node holds the EUD's MAC as a local client; not
    /// while the node has no mesh interface (off, or booting).
    fn holds(&mut self, eud: EudVeth)
    -> impl Future<Output = Result<bool, AnnounceProblem>> + Send;

    /// Sends one announcement of `eud` from its end ([`EudVeth::eud_end`]), in its namespace.
    fn announce(
        &mut self,
        eud: EudVeth,
    ) -> impl Future<Output = Result<Announced, PortError>> + Send;
}

/// What came of an announcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Announced {
    /// It went out of the EUD's end.
    Sent,
    /// The EUD is unplugged: its end is down, and nothing went out.
    Unplugged,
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
    /// The kernel refused the request.
    #[error("the kernel refused it")]
    Refused(#[source] io::Error),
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
    /// A thread could not enter a namespace this run made.
    #[error("entering network namespace {netns}")]
    Enter {
        /// The namespace.
        netns: Netns,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A netlink socket could not be opened.
    #[error("opening a {0} socket")]
    Socket(NetlinkSocket, #[source] io::Error),
    /// A generic netlink socket could not be opened.
    #[error("opening a generic netlink socket")]
    GenericSocket(#[source] genetlink::GenetlinkError),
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
    /// A generic netlink request could not be sent.
    #[error("a generic netlink request")]
    Genetlink(#[source] genetlink::GenetlinkError),
    /// An nl80211 request failed. Boxed, as it is the largest of these errors (80 bytes in
    /// wl-nl80211 1.0.0-rc3), and every result of a port carries this type.
    #[error("an nl80211 request")]
    Nl80211(#[source] Box<wl_nl80211::Nl80211Error>),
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
    /// An rtnetlink exchange failed: the socket, or a reply that is not one. Boxed, as
    /// [`Self::Nl80211`] is (80 bytes in rtnetlink 1.0.0-rc2).
    #[error("rtnetlink")]
    Rtnetlink(#[source] Box<rtnetlink::Error>),
    /// The task doing the work failed (it panicked, or the runtime is shutting down).
    #[error("the task doing it failed")]
    Task(#[from] tokio::task::JoinError),
    /// The kernel acknowledged nothing.
    #[error("the kernel did not reply")]
    NoReply,
    /// The radio's name is taken, and the kernel gave the new radio a name of its own (cfg80211
    /// does so without an error).
    #[error("the name {0} is taken")]
    NameTaken(Radio),
    /// systemd did not do what it was asked. Boxed, as [`Self::Nl80211`] is (96 bytes since it
    /// holds the unit's name, measured 2026-12-30).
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
            Self::Refused(_) => "refused",
            Self::File { .. } => "io",
            Self::Enter { .. } => "enter-namespace",
            Self::Socket(..) | Self::GenericSocket(_) => "socket",
            Self::Thread(_) => "thread",
            Self::WiphyIndex { .. } => "wiphy-index",
            Self::Genetlink(_) | Self::Nl80211(_) | Self::Rtnetlink(_) => "netlink",
            Self::NoCardMax { .. } => "no-card-max",
            Self::Wserver(e) => e.kind(),
            Self::Task(_) => "task",
            Self::NoReply => "no-reply",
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

/// The error of an rtnetlink request: the kernel's refusal is its errno ([`PortError::Refused`]),
/// anything else the exchange's failure ([`PortError::Rtnetlink`]).
pub(super) fn refused(e: rtnetlink::Error) -> PortError {
    if let rtnetlink::Error::NetlinkError(message) = &e {
        PortError::Refused(message.to_io())
    } else {
        PortError::Rtnetlink(Box::new(e))
    }
}

/// Whether the kernel's refusal `error` says the interface asked about is not there (`ENODEV`).
pub(super) fn gone(error: &io::Error) -> bool {
    error.raw_os_error() == Some(nix::libc::ENODEV)
}

/// Runs the `connection` of a netlink socket of kind `socket` until it ends. One that ends with an
/// error, the socket's, has already failed every request still waiting with it (netlink-proto), so
/// here it is only logged.
pub(super) async fn run_connection<E: std::error::Error + 'static>(
    socket: NetlinkSocket,
    connection: impl Future<Output = Result<(), E>>,
) {
    if let Err(e) = connection.await {
        tracing::warn!(%socket, error = crate::as_dyn_error(&e), "a netlink connection ended");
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

/// A netlink socket skein-sim opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(strum::VariantArray))]
pub enum NetlinkSocket {
    /// Generic netlink, for hwsim and nl80211.
    Generic,
    /// rtnetlink, for links.
    Route,
}

impl fmt::Display for NetlinkSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Generic => "generic netlink",
            Self::Route => "rtnetlink",
        })
    }
}

#[cfg(test)]
mod tests {
    use netlink_packet_core::ErrorMessage;
    use nix::libc::{ENODEV, EPERM};
    use rstest::rstest;
    use strum::VariantArray as _;

    use super::*;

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
        assert_eq!(
            PortError::Socket(NetlinkSocket::Generic, io::Error::other("no")).to_string(),
            "opening a generic netlink socket"
        );
        let generic = PortError::GenericSocket(genetlink::GenetlinkError::NoMessageReceived);
        assert_eq!(generic.to_string(), "opening a generic netlink socket");
        assert_eq!(generic.kind(), "socket");
    }

    /// The kernel's NACK of `errno`, which it carries negated as its code (netlink(7)).
    fn nack(errno: i32) -> rtnetlink::Error {
        let code = errno.checked_neg().expect("an errno");
        rtnetlink::Error::NetlinkError(ErrorMessage::new(code, Vec::new(), Vec::new()))
    }

    #[rstest]
    #[case::enodev(nack(ENODEV), "refused", Some(ENODEV), true)]
    #[case::eperm(nack(EPERM), "refused", Some(EPERM), false)]
    #[case::a_failed_request(rtnetlink::Error::RequestFailed, "netlink", None, false)]
    fn an_rtnetlink_error_is_the_kernels_errno_or_the_exchanges_failure_and_enodev_is_gone(
        #[case] error: rtnetlink::Error,
        #[case] kind: &str,
        #[case] errno: Option<i32>,
        #[case] is_gone: bool,
    ) {
        let error = refused(error);
        let refusal = if let PortError::Refused(source) = &error {
            Some(source)
        } else {
            None
        };
        assert_eq!(error.kind(), kind);
        assert_eq!(refusal.and_then(io::Error::raw_os_error), errno);
        // As links.rs and metrics/netlink.rs ask: `Err(PortError::Refused(e)) if gone(&e)`.
        assert_eq!(refusal.is_some_and(gone), is_gone);
    }

    #[test]
    fn every_file_action_and_netlink_socket_reads_as_the_errors_name_it() {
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
        for &socket in NetlinkSocket::VARIANTS {
            let text = match socket {
                NetlinkSocket::Generic => "generic netlink",
                NetlinkSocket::Route => "rtnetlink",
            };
            assert_eq!(socket.to_string(), text, "{socket:?}");
        }
    }
}
