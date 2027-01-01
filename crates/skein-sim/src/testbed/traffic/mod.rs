// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's flows on the testbed (ADR-110): generators and receivers in the EUDs' namespaces, in
//! skein-sim itself, which write what they measure (`rows`).
//!
//! Each flow runs in its window, from the run's t = 0, and its receiving end listens until the run
//! stops, so a datagram that arrives after the window still counts. Its sockets are made in its
//! EUDs' namespaces, bound to the EUDs' addresses (10.73.N.100, until DHCP in S3.11) and to ports
//! the kernel chooses; the sender learns the receiver's port in the process, so no port is set
//! aside for them. A TCP client's socket alone is not bound: `connect()` picks its port, as for a
//! phone's app, and the route its address (ADR-167). A multicast flow's are bound to its group's port instead, and PTT's are in the
//! nodes' namespaces, at their management addresses (10.73.N.1), as pttd's will be (ADR-121).
//! Every datagram carries its flow, its sequence number among its sender's and its send time
//! (`packet`), and every namespace shares simhost's one clock: the receiver knows each
//! datagram's one-way delay exactly. It leaves out a datagram that is not its flow's, and one of
//! its flow's longer than any flow sends or from none of its senders: each is counted by kind and
//! logged once a minute (`LeftOut`), but for one not the flow's at a group's or the broadcasts'
//! receiver, which gets those of every flow to them. Only PTT is marked, CS6 as pttd marks it
//! (07 §7.1): an EUD sends unmarked, as a phone does, and its node classes what it forwards
//! (S3.10).
//!
//! - **`probe`:** [`PROBE_SIZE`] datagrams every [`PROBE_INTERVAL`] (T3).
//! - **`bulk` over UDP:** datagrams of its size at its rate.
//! - **`bulk` over TCP:** as much as TCP takes, or no more than its cap, in chunks of
//!   [`FULL_SEGMENT`] at the cap's rate. A connection that cannot open, or that closes, is tried
//!   again a second after ([`RETRY`]), each attempt given [`CONNECT_TIMEOUT`]; the receiver counts
//!   the bytes of each second.
//! - **`cot` and `geochat`:** each sender's EUD sends a datagram of the flow's size to ATAK's SA or
//!   chat group every period, the first at its phase in the period, which the run draws
//!   ([`report_phase`]); every EUD of the run receives, joining the group or, if it never sends
//!   IGMP, reading what reaches it (`multicast`).
//! - **`broadcast`:** the same, each sender's EUD to the mesh subnet's broadcast address
//!   ([`MESH_BROADCAST`]) at its own socket's port; every EUD of the run reads them off a packet
//!   socket, whatever its IGMP (`multicast`, ADR-140).
//! - **`ptt`:** the talkers take turns in their order, one a period, each turn a burst of RTP
//!   frames from the talker's node to the talkgroup (`multicast`); every node of the run receives.
//! - **`tcp_tls` between EUDs:** a TLS 1.3 session every period, each a full handshake, a request
//!   and a response of the flow's size, with the period to complete in (`sessions`, `tls`).
//! - **Other kinds** are placeholders until their task: each logs when its window opens.
//!
//! [`ThreadedTraffic`] runs the flows on a thread of their own with a runtime of its own, so a busy
//! flow never delays the links' updates or the events; `play` is what runs there, and what the
//! tests run on a paused clock with the fake network.
//!
//! The flows' sockets are a port of their own, [`Sockets`], with its error, [`SocketError`]: the
//! flows are its one consumer, and `sockets` its adapter on simhost (`NetnsSockets`).

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fmt;
use std::future::{self, Future};
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::num::NonZeroU16;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures::StreamExt as _;
use futures::TryFutureExt as _;
use futures::future::{try_join, try_join_all};
use futures::stream::FuturesUnordered;
use skein_common::identity::{MESH_BROADCAST, NodeId};
use skein_common::mtu::BAT0_MTU;
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use skein_common::radio::groups::{CHAT_GROUP, SA_GROUP, Talkgroup};
use skein_sim_model::ids::{FlowIndex, Seed};
use skein_sim_model::records;
use skein_sim_model::scenario::{
    BulkLoad, DATAGRAM_MAX_BYTES, DatagramSize, Directed, Flow, FlowName, Igmp, Measure,
    PROBE_INTERVAL, PROBE_SIZE, PttTiming, Reports, RtpStart, Sessions, TlsSessions,
    Traffic as Kind, TrafficKind, report_phase, rtp_start,
};
use skein_sim_model::units::{PositiveSeconds, Rate};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::time::{Instant, sleep_until, timeout};
use tracing::{debug, info};
use zerocopy::IntoBytes as _;

use self::multicast::{
    FRAME, FRAMES_PER_REPORT, OPUS_PAYLOAD, PttDatagram, RTP_DATAGRAM, RTP_HEADER, Report, Rtp,
    Talkspurt, rtp_timestamp,
};
use self::packet::{Header, Outgoing};
use self::rows::{CloseReason, DatagramEvent, Destination, Row, Rows, StreamEvent};
use self::schedule::{Deadline, Schedule};
use self::sessions::SessionsJob;
use self::tls::TlsSetupError;
use super::clock::{since, ticks};
use super::plan::{Netns, eud_address};
use super::ports::{EnterError, Entrances, NotHeld};
use super::recorder::{ByKind, Counted, RecorderError, Threaded, ThreadedRecorder, WorkError};
use super::wire::{IPV4_HEADER, UDP_HEADER};
use crate::output::RunDir;

mod multicast;
mod packet;
mod rows;
mod schedule;
mod sessions;
mod sockets;
mod tls;

pub(crate) use multicast::{Marking, Membership};
pub(crate) use rows::read;
pub(crate) use sockets::NetnsSockets;

/// How long a TCP connection may take to open before it is tried again.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(1);
/// How long after a failed or closed connection the next is tried.
pub(crate) const RETRY: Duration = Duration::from_secs(1);
/// `sizeof(struct tcphdr)`: a TCP header without options.
const TCP_HEADER: usize = 20;
/// TCP's timestamps option as Linux sends it in every segment of a connection that agreed on it:
/// its 10 bytes (RFC 7323 §3.2) after two NOPs (RFC 7323 Appendix A). The kernel's
/// `TCPOLEN_TSTAMP_ALIGNED` is its own (`include/net/tcp.h`), not uapi.
const TCP_TIMESTAMPS: usize = 12;
/// A full segment's payload on the mesh, `bat0`'s MTU less the IPv4 and TCP headers and the
/// timestamps (ADR-110, ADR-126): what a capped stream writes at a time, and the segment size a
/// connection reports (`TCP_MAXSEG`) when nothing lowered it.
pub(crate) const FULL_SEGMENT: u16 = 1448;
#[expect(
    clippy::as_conversions,
    reason = "u16 to usize widens; From is not callable in a const"
)]
const _: () =
    assert!(FULL_SEGMENT as usize == BAT0_MTU as usize - IPV4_HEADER - TCP_HEADER - TCP_TIMESTAMPS);
// The model's largest datagram is `bat0`'s MTU less the IPv4 and UDP headers (04 §4.3), checked
// here, where the headers' sizes are cited.
#[expect(
    clippy::as_conversions,
    reason = "u16 to usize widens; From is not callable in a const"
)]
const _: () = assert!(DATAGRAM_MAX_BYTES as usize == BAT0_MTU as usize - IPV4_HEADER - UDP_HEADER);
/// A full segment's payload, as a capped stream's schedule counts it.
const FULL_SEGMENT_BYTES: NonZeroU16 = match NonZeroU16::new(FULL_SEGMENT) {
    Some(bytes) => bytes,
    None => panic!("a segment carries data"),
};
/// The probe's datagrams, one every [`PROBE_INTERVAL`] (T3).
const PROBE_SCHEDULE: Schedule = match Schedule::every(PROBE_INTERVAL) {
    Some(schedule) => schedule,
    None => panic!("the probe sends at intervals"),
};
/// A talkspurt's frames, one every [`FRAME`] (07 §7.1).
const FRAME_SCHEDULE: Schedule = match Schedule::every(FRAME) {
    Some(schedule) => schedule,
    None => panic!("a frame takes time"),
};
/// What a greedy stream writes at a time.
const GREEDY_CHUNK: usize = 64 * 1024;
/// A received datagram's room: more than the largest a flow sends.
const DATAGRAM_ROOM: usize = 2048;
/// How often a flow's receiver logs the datagrams it left out that it should not have got: once a
/// minute, as the metrics' failed dumps (ADR-111 item 7), from the run's t = 0.
const LEFT_OUT_LOGGED_EVERY: Duration = Duration::from_secs(60);
/// How often the flows' files are written out.
const FLUSH_PERIOD: Duration = Duration::from_secs(1);
/// The time over which a stream's receiver counts bytes.
const COUNT_PERIOD: Duration = Duration::from_secs(1);

/// Where a flow's socket is: a namespace, and the address it binds, or, for a TCP client, the
/// address the route picks (ADR-167).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Endpoint {
    netns: Netns,
    address: Ipv4Addr,
}

impl Endpoint {
    /// Node `node`'s EUD: its namespace, and its address ([`eud_address`]).
    #[must_use]
    pub(crate) const fn eud(node: NodeId) -> Self {
        Self {
            netns: Netns::Eud(node),
            address: eud_address(node),
        }
    }

    /// Node `node` itself: its namespace, and its management address on `br0` (04 §9).
    #[must_use]
    pub(crate) const fn node(node: NodeId) -> Self {
        Self {
            netns: Netns::Node(node),
            address: node.management_ip(),
        }
    }

    /// The namespace.
    #[must_use]
    pub(crate) const fn netns(self) -> Netns {
        self.netns
    }

    /// The address.
    #[must_use]
    pub(crate) const fn address(self) -> Ipv4Addr {
        self.address
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} in {}", self.address, self.netns)
    }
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
    ) -> impl Future<Output = Result<Self::Datagram, SocketError>> + Send;

    /// A UDP socket at `at` that sends to multicast groups: out of `at`'s address, with TTL 1 and
    /// no loopback, its packets marked `marking`.
    fn multicast(
        &self,
        at: Endpoint,
        marking: Marking,
    ) -> impl Future<Output = Result<Self::Datagram, SocketError>> + Send;

    /// A receiver at `at` of the datagrams to `group`: one that joins it on `at`'s address, or one
    /// that never does and reads what reaches `at`'s namespace (`membership`).
    fn group(
        &self,
        at: Endpoint,
        group: SocketAddrV4,
        membership: Membership,
    ) -> impl Future<Output = Result<Self::Group, SocketError>> + Send;

    /// A UDP socket at `at` that may send to the mesh subnet's broadcast address (`SO_BROADCAST`),
    /// unmarked (ADR-140).
    fn broadcast_sender(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<Self::Datagram, SocketError>> + Send;

    /// A receiver at `at` of the datagrams to the mesh subnet's broadcast address, on any port: it
    /// reads what reaches `at`'s namespace (ADR-140).
    fn broadcast_receiver(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<Self::Group, SocketError>> + Send;

    /// A TCP listener at `at`.
    fn listen(
        &self,
        at: Endpoint,
    ) -> impl Future<Output = Result<Self::Listener, SocketError>> + Send;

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

    /// Waits for a datagram and puts it in `buffer`; its length. Cancel-safe: dropped before it
    /// is ready, it took no datagram, as a flow's receiver drops it each minute to log what it left
    /// out (`receive_each`).
    fn recv(&self, buffer: &mut [u8]) -> impl Future<Output = io::Result<usize>> + Send;
}

/// A receiver of a multicast group's datagrams, or of the mesh subnet's broadcasts, of
/// [`Sockets`].
pub(crate) trait Group {
    /// Waits for a datagram to the group, or to the broadcast address, from an address other than
    /// its own, and puts it in `buffer`: where its payload is there, and its source. Cancel-safe,
    /// as [`Datagram::recv`] is.
    fn recv_from(
        &self,
        buffer: &mut [u8],
    ) -> impl Future<Output = io::Result<(Range<usize>, Ipv4Addr)>> + Send;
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

/// Why a flow's socket could not be made (ADR-110): the error of the flows' sockets port,
/// `Sockets`.
#[derive(Debug, Error)]
pub enum SocketError {
    /// Its endpoint's namespace is not the testbed's.
    #[error(transparent)]
    NotHeld(#[from] NotHeld),
    /// Its endpoint's namespace could not be entered, or the work there could not run.
    #[error(transparent)]
    Enter(#[from] EnterError),
    /// It could not be made, set or bound at its endpoint.
    #[error("a socket for a flow at {0}")]
    Make(Endpoint, #[source] io::Error),
}

impl SocketError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NotHeld(e) => e.kind(),
            Self::Enter(e) => e.kind(),
            Self::Make(..) => "flow-socket",
        }
    }
}

/// What a run's flows need of the run besides themselves: its length, its seed, which they draw
/// from (ADR-121), and its nodes.
#[derive(Debug, Clone)]
pub(crate) struct Setting {
    /// The run's length.
    duration: Duration,
    /// The run's seed.
    seed: Seed,
    /// Every node, with its EUD's IGMP if it has an EUD.
    nodes: BTreeMap<NodeId, Option<Igmp>>,
}

impl Setting {
    /// A run of `duration` and `seed`, of `nodes`, each with its EUD's IGMP if it has an EUD.
    #[must_use]
    pub(crate) fn new(
        duration: Duration,
        seed: Seed,
        nodes: impl IntoIterator<Item = (NodeId, Option<Igmp>)>,
    ) -> Self {
        Self {
            duration,
            seed,
            nodes: nodes.into_iter().collect(),
        }
    }

    /// Every EUD of the run, in ID order, and how it receives a group's datagrams.
    fn euds(&self) -> impl Iterator<Item = (NodeId, Membership)> + '_ {
        self.nodes
            .iter()
            .filter_map(|(&node, &igmp)| Some((node, membership(igmp?))))
    }

    /// Every node of the run with an EUD, in ID order.
    fn eud_nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.euds().map(|(node, _)| node)
    }

    /// Every node of the run, in ID order.
    fn nodes(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.nodes.keys().copied()
    }
}

/// How an EUD receives a group's datagrams, given whether it sends IGMP.
const fn membership(igmp: Igmp) -> Membership {
    match igmp {
        Igmp::Joins => Membership::Joins,
        Igmp::Never => Membership::Listens,
    }
}

/// A flow of the run as the generators run it: its window from the run's t = 0, and its job.
#[derive(Debug, Clone)]
pub(crate) struct FlowPlan {
    index: FlowIndex,
    name: FlowName,
    start: Duration,
    end: Duration,
    job: Job,
}

/// What a flow's generator does, in the model's terms.
#[derive(Debug, Clone)]
enum Job {
    /// Datagrams of `size` on `schedule`, from the sender's EUD to the receiver's.
    Datagrams {
        directed: Directed,
        schedule: Schedule,
        size: DatagramSize,
    },
    /// A TCP stream from the sender's EUD to the receiver's, capped or not.
    Stream {
        directed: Directed,
        cap: Option<Rate>,
    },
    /// `cot`, `geochat` or `broadcast`.
    Reports(GroupReports),
    /// `ptt`.
    Talk(Talks),
    /// `tcp_tls` between two EUDs.
    Sessions(SessionsJob),
    /// Not generated yet: the task that adds it.
    Placeholder {
        kind: TrafficKind,
        until: PendingTask,
    },
}

/// The work of 12 that adds a kind of traffic skein-sim does not generate yet. The text form is
/// its ID in 12, which the placeholder's log line names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
enum PendingTask {
    /// The gateway node, for `internet` flows and `tcp_tls` to the internet.
    #[strum(to_string = "S6.02")]
    Gateway,
    /// videod, for `video_source` and `video_subscribe`.
    #[strum(to_string = "A3")]
    Video,
}

impl TextForm for PendingTask {
    const WHAT: &'static str = "pending task";
}

/// What the EUDs of a `cot`, `geochat` or `broadcast` flow send (ADR-121, ADR-140): each sender's
/// EUD a datagram of `size` where `reach` says every `every`, the first at its phase after the
/// window opens; every EUD of the run receives.
#[derive(Debug, Clone)]
struct GroupReports {
    reach: Reach,
    /// Each sender, and its phase.
    senders: NonEmpty<(NodeId, Duration)>,
    every: PositiveSeconds,
    size: DatagramSize,
}

/// Where a reports flow's datagrams go, and how each EUD of the run receives them.
#[derive(Debug, Clone)]
enum Reach {
    /// `cot` and `geochat`: a multicast group, each EUD of the run joining it or reading what
    /// reaches it, as its IGMP says (ADR-121).
    Group {
        group: SocketAddrV4,
        receivers: Vec<(NodeId, Membership)>,
    },
    /// `broadcast`: the mesh subnet's broadcast address, at each sender's own port; each EUD of
    /// the run reads it off a packet socket (ADR-140).
    Broadcast { receivers: Vec<NodeId> },
}

/// How a `ptt` flow talks (ADR-121): turn k starts k periods after the window opens and is talker
/// k mod n's, a burst of frames from its node to the talkgroup's RTP group, with its reports to its
/// RTCP group; every node of the run receives.
#[derive(Debug, Clone)]
struct Talks {
    talkgroup: Talkgroup,
    /// Each talker, in the order they take turns, and where its RTP starts.
    talkers: NonEmpty<(NodeId, RtpStart)>,
    timing: PttTiming,
    /// Every node of the run.
    listeners: Vec<NodeId>,
}

impl FlowPlan {
    /// The plans of `flows`, each with its index (`Run::flows`), in a run of `setting`.
    #[must_use]
    pub(crate) fn of<'f>(
        flows: impl IntoIterator<Item = (FlowIndex, &'f Flow)>,
        setting: &Setting,
    ) -> Vec<Self> {
        flows
            .into_iter()
            .map(|(index, flow)| Self {
                index,
                name: flow.name().clone(),
                start: flow.window().start(),
                end: flow.window().end(setting.duration),
                job: Job::of(flow.traffic(), index, setting),
            })
            .collect()
    }

    /// Its name.
    const fn name(&self) -> &FlowName {
        &self.name
    }

    /// What its file holds; `None` for a placeholder, which has none. It is what the model says
    /// the flow's traffic has (`Traffic::measure`), which the asserts read (asserted).
    const fn measure(&self) -> Option<Measure> {
        match self.job {
            Job::Datagrams { .. } | Job::Reports(_) | Job::Talk(_) => Some(Measure::Datagrams),
            Job::Stream { .. } => Some(Measure::Stream),
            Job::Sessions(_) => Some(Measure::Sessions),
            Job::Placeholder { .. } => None,
        }
    }
}

impl Job {
    /// What flow `index` of a run of `setting` does to send `traffic`.
    fn of(traffic: &Kind, index: FlowIndex, setting: &Setting) -> Self {
        let placeholder = |until| Self::Placeholder {
            kind: traffic.kind(),
            until,
        };
        let group = |group| Reach::Group {
            group,
            receivers: setting.euds().collect(),
        };
        match *traffic {
            Kind::Cot(ref reports) => Self::reports(group(SA_GROUP), reports, index, setting),
            Kind::Geochat(ref reports) => Self::reports(group(CHAT_GROUP), reports, index, setting),
            Kind::Broadcast(ref reports) => {
                let reach = Reach::Broadcast {
                    receivers: setting.eud_nodes().collect(),
                };
                Self::reports(reach, reports, index, setting)
            }
            Kind::Ptt {
                talkgroup,
                ref talkers,
                timing,
            } => Self::Talk(Talks {
                talkgroup,
                talkers: talkers
                    .nodes()
                    .mapped_ref(|&node| (node, rtp_start(setting.seed, index, node))),
                timing,
                listeners: setting.nodes().collect(),
            }),
            Kind::Probe(directed) => Self::Datagrams {
                directed,
                schedule: PROBE_SCHEDULE,
                size: PROBE_SIZE,
            },
            Kind::Bulk {
                directed,
                load: BulkLoad::Udp { rate, size },
            } => Self::Datagrams {
                directed,
                schedule: Schedule::at_rate(rate, size.into()),
                size,
            },
            Kind::Bulk {
                directed,
                load: BulkLoad::Tcp { cap },
            } => Self::Stream { directed, cap },
            Kind::TcpTls(sessions) => {
                Self::sessions(sessions).unwrap_or_else(|| placeholder(PendingTask::Gateway))
            }
            Kind::Internet { .. } => placeholder(PendingTask::Gateway),
            Kind::VideoSource { .. } | Kind::VideoSubscribe { .. } => {
                placeholder(PendingTask::Video)
            }
        }
    }

    /// The sessions of a `tcp_tls` flow between two EUDs; `None` for one to the internet, which
    /// S6.02 adds.
    const fn sessions(sessions: Sessions) -> Option<Self> {
        match sessions.to() {
            TlsSessions::ToNode(directed) => Some(Self::Sessions(SessionsJob {
                directed,
                every: sessions.every(),
                size: sessions.size(),
            })),
            TlsSessions::ToInternet { .. } => None,
        }
    }

    /// Flow `index`'s `reports` where `reach` says, in a run of `setting`.
    fn reports(reach: Reach, reports: &Reports, index: FlowIndex, setting: &Setting) -> Self {
        let every = reports.every();
        Self::Reports(GroupReports {
            reach,
            senders: reports
                .from()
                .nodes()
                .mapped_ref(|&node| (node, report_phase(setting.seed, index, node, every))),
            every,
            size: reports.size(),
        })
    }
}

/// Plays `flows` from `start`, the run's t = 0, with sockets from `sockets`, handing their rows to
/// `rows` and having them written out each second. Returns only if a flow fails.
async fn play<S: Sockets>(
    flows: &[FlowPlan],
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> RecorderError<TrafficError> {
    let each = try_join_all(flows.iter().map(|flow| run(flow, sockets, rows, start)));
    let flows = async {
        match each.await {
            Err(e) => e,
            // Only a run without flows gets here: nothing to do.
            Ok(_) => future::pending().await,
        }
    };
    let flush = async {
        let mut ticks = ticks(
            start.checked_add(FLUSH_PERIOD).unwrap_or(start),
            FLUSH_PERIOD,
        );
        loop {
            ticks.tick().await;
            if let Err(gone) = rows.flush().await {
                return gone.into();
            }
        }
    };
    tokio::select! {
        e = flows => e,
        e = flush => e,
    }
}

/// Runs `flow` once its window opens; returns only if it fails.
async fn run<S: Sockets>(
    flow: &FlowPlan,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    Deadline::after(start, flow.start).reached().await;
    match flow.job {
        Job::Datagrams {
            directed,
            schedule,
            size,
        } => datagrams(flow, directed, schedule, size, sockets, rows, start).await,
        Job::Stream { directed, cap } => stream(flow, directed, cap, sockets, rows, start).await,
        Job::Reports(ref job) => reports(flow, job, sockets, rows, start).await,
        Job::Talk(ref job) => talk(flow, job, sockets, rows, start).await,
        Job::Sessions(job) => sessions::sessions(flow, job, sockets, rows, start).await,
        Job::Placeholder { kind, until } => {
            info!(flow = %flow.name, %kind, %until, "traffic placeholder: not generated yet");
            future::pending().await
        }
    }
}

/// Runs `each` together until one fails; never returns otherwise, even when there are none, or
/// when all end.
async fn until_failure<T, F>(
    each: impl IntoIterator<Item = F>,
) -> Result<Infallible, RecorderError<TrafficError>>
where
    F: Future<Output = Result<T, RecorderError<TrafficError>>>,
{
    try_join_all(each).await?;
    future::pending().await
}

/// Runs a flow's `receivers`, then its `senders`, together until one fails; never returns
/// otherwise, even once every sender's window closed.
async fn receive_and_send<R, S>(
    receivers: impl IntoIterator<Item = R>,
    senders: impl IntoIterator<Item = S>,
) -> Result<Infallible, RecorderError<TrafficError>>
where
    R: Future<Output = Result<Infallible, RecorderError<TrafficError>>>,
    S: Future<Output = Result<(), RecorderError<TrafficError>>>,
{
    tokio::try_join!(until_failure(receivers), until_failure(senders)).map(|(never, _)| never)
}

/// A datagram flow: its receiver, then its sender, which sends in the window.
async fn datagrams<S: Sockets>(
    flow: &FlowPlan,
    directed: Directed,
    schedule: Schedule,
    size: DatagramSize,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    let receiver = sockets
        .datagram(Endpoint::eud(directed.receiver()))
        .await
        .map_err(TrafficError::Socket)?;
    let sender = sockets
        .datagram(Endpoint::eud(directed.sender()))
        .await
        .map_err(TrafficError::Socket)?;
    let sending = Sending {
        from: directed.sender(),
        to: Destination::Node(directed.receiver()),
        target: SocketAddrV4::new(eud_address(directed.receiver()), receiver.port()),
        first: flow.start,
    };
    let receive = receive_datagrams(flow, directed, &receiver, rows, start);
    let send = send_datagrams(flow, sending, schedule, size, &sender, rows, start);
    receive_and_send([receive], [send]).await
}

/// Where a sender of a datagram flow sends: from `from`, to `target`, which is `to`'s, the first
/// datagram `first` after the run's t = 0.
#[derive(Debug, Clone, Copy)]
struct Sending {
    from: NodeId,
    to: Destination,
    target: SocketAddrV4,
    first: Duration,
}

/// Sends a sender's datagrams on `schedule` from its first until the window's end.
async fn send_datagrams<D: Datagram>(
    flow: &FlowPlan,
    sending: Sending,
    schedule: Schedule,
    size: DatagramSize,
    socket: &D,
    rows: &Rows,
    start: Instant,
) -> Result<(), RecorderError<TrafficError>> {
    let mut datagram = Outgoing::new(size);
    let (mut sent, mut late, mut refused) = (0_u64, 0_u64, 0_u64);
    let first = Deadline::after(start, sending.first);
    for (n, due) in schedule.due_from(first, Deadline::after(start, flow.end)) {
        sleep_until(due).await;
        if Instant::now().saturating_duration_since(due) > schedule.interval() {
            late = late.saturating_add(1);
        }
        let t = since(start);
        let seq = u64::from(n);
        let header = Header {
            flow: flow.index,
            seq,
            sent: t,
        };
        match socket.send_to(datagram.with(header), sending.target).await {
            Ok(()) => {
                sent = sent.saturating_add(1);
                let row = Row::Datagram(records::Datagram {
                    t,
                    event: DatagramEvent::Sent { to: sending.to },
                    sender: sending.from,
                    seq,
                    bytes: size.get(),
                });
                rows.send((flow.index, row)).await?;
            }
            Err(error) => {
                refused = refused.saturating_add(1);
                debug!(flow = %flow.name, sender = %sending.from, seq, %error, "datagram refused");
            }
        }
    }
    info!(
        flow = %flow.name, sender = %sending.from, sent, late, refused,
        "the flow's window closed"
    );
    Ok(())
}

/// A flow's receiving socket, as [`receive_each`] reads it. The trait promises its future is
/// `Send`, as the flows' work is a task of their runtime (ADR-157 item 3): rustc cannot prove it
/// of an `AsyncFnMut`'s, which borrows the buffer for any lifetime ("`Send` is not general
/// enough").
trait Receiver {
    /// What it says of a datagram's source.
    type Source;

    /// What it makes of a datagram that is not the flow's.
    const STRAYS: Strays;

    /// Waits for a datagram and puts it in `buffer`: where its payload is there, and its source.
    fn receive(
        &self,
        buffer: &mut [u8],
    ) -> impl Future<Output = io::Result<(Range<usize>, Self::Source)>> + Send;
}

/// What a flow's receiver makes of a datagram that is not the flow's.
#[derive(Debug, Clone, Copy)]
enum Strays {
    /// A problem, counted: its socket is the flow's own, whose port no other sender has.
    Counted,
    /// Expected, and left out unseen: a group, or the mesh subnet's broadcast address, which every
    /// flow to it shares, as any other sender to it.
    Expected,
}

/// A datagram flow's receiving socket, which says nothing of a datagram's source: the flow has
/// one sender.
struct Unicast<'a, D>(&'a D);

impl<D: Datagram> Receiver for Unicast<'_, D> {
    type Source = ();

    const STRAYS: Strays = Strays::Counted;

    fn receive(
        &self,
        buffer: &mut [u8],
    ) -> impl Future<Output = io::Result<(Range<usize>, ())>> + Send {
        self.0.recv(buffer).map_ok(|length| (0..length, ()))
    }
}

impl<G: Group> Receiver for G {
    type Source = Ipv4Addr;

    const STRAYS: Strays = Strays::Expected;

    fn receive(
        &self,
        buffer: &mut [u8],
    ) -> impl Future<Output = io::Result<(Range<usize>, Ipv4Addr)>> + Send {
        self.recv_from(buffer)
    }
}

/// A datagram a flow's receiver left out that it should not have got: counted by kind, and logged
/// once a minute and when the run stops ([`ByKind`]).
#[derive(Debug, Error)]
enum LeftOut {
    /// On the flow's own socket, a datagram that is not the flow's.
    #[error("{bytes} bytes for flow {flow} at node {by}, not the flow's")]
    Stray {
        /// The flow.
        flow: FlowName,
        /// The receiving node.
        by: NodeId,
        /// The datagram's bytes.
        bytes: usize,
    },
    /// A datagram of the flow longer than any flow sends, or cut short at the receiver's room
    /// ([`DATAGRAM_ROOM`]).
    #[error("a datagram of flow {flow} at node {by} of {bytes} bytes, longer than any flow sends")]
    TooLong {
        /// The flow.
        flow: FlowName,
        /// The receiving node.
        by: NodeId,
        /// The datagram's bytes, as received.
        bytes: usize,
    },
    /// A datagram of the flow from an address none of its senders has.
    #[error("a datagram of flow {flow} at node {by} from {from}, which none of its senders has")]
    UnknownSender {
        /// The flow.
        flow: FlowName,
        /// The receiving node.
        by: NodeId,
        /// The datagram's source address.
        from: Ipv4Addr,
    },
}

impl Counted for LeftOut {
    const LOGGED_AS: &'static str = "flow datagrams left out in the last minute";

    fn kind(&self) -> &'static str {
        match self {
            Self::Stray { .. } => "flow-datagram-stray",
            Self::TooLong { .. } => "flow-datagram-too-long",
            Self::UnknownSender { .. } => "flow-sender-unknown",
        }
    }
}

/// Records every datagram of the flow that `socket` brings `by`, until the run stops: its header
/// where `framing` puts it, its sender the one `sender_of` finds from what `socket` says of its
/// source. One that is not the flow's is left out, as the socket's [`Receiver::STRAYS`] says; one
/// of the flow's longer than any flow sends, or from none of its senders, is left out and counted.
async fn receive_each<R: Receiver>(
    flow: &FlowPlan,
    by: NodeId,
    framing: Framing,
    socket: &R,
    sender_of: impl Fn(R::Source) -> Result<NodeId, LeftOut>,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    let mut buffer = vec![0; DATAGRAM_ROOM];
    let mut left_out = ByKind::new(1);
    let mut minutes = ticks(
        start.checked_add(LEFT_OUT_LOGGED_EVERY).unwrap_or(start),
        LEFT_OUT_LOGGED_EVERY,
    );
    loop {
        let received = tokio::select! {
            // Both are cancel-safe: a receive cancelled took no datagram ([`Datagram::recv`],
            // [`Group::recv_from`]).
            biased;
            _ = minutes.tick() => {
                left_out.tick();
                continue;
            }
            received = socket.receive(&mut buffer) => received,
        };
        let (payload, from) = received.map_err(|source| TrafficError::Receive {
            flow: flow.name.clone(),
            source,
        })?;
        let t = since(start);
        let datagram = buffer.get(payload).unwrap_or_default();
        let header = datagram.get(framing.header_at()..).and_then(Header::read);
        let Some(header) = header.filter(|header| header.flow == flow.index) else {
            match R::STRAYS {
                Strays::Counted => left_out.add(LeftOut::Stray {
                    flow: flow.name.clone(),
                    by,
                    bytes: datagram.len(),
                }),
                Strays::Expected => {}
            }
            continue;
        };
        // No flow sends one longer than the model's largest, which a row's `u16` holds.
        let bytes = u16::try_from(datagram.len())
            .ok()
            .filter(|&bytes| bytes <= DATAGRAM_MAX_BYTES);
        let Some(bytes) = bytes else {
            left_out.add(LeftOut::TooLong {
                flow: flow.name.clone(),
                by,
                bytes: datagram.len(),
            });
            continue;
        };
        let sender = match sender_of(from) {
            Ok(sender) => sender,
            Err(unknown) => {
                left_out.add(unknown);
                continue;
            }
        };
        let row = Row::Datagram(records::Datagram {
            t,
            event: DatagramEvent::Received {
                by,
                sent: header.sent,
            },
            sender,
            seq: header.seq,
            bytes,
        });
        rows.send((flow.index, row)).await?;
    }
}

/// Records every datagram of the flow that arrives, until the run stops.
async fn receive_datagrams<D: Datagram>(
    flow: &FlowPlan,
    directed: Directed,
    socket: &D,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    receive_each(
        flow,
        directed.receiver(),
        Framing::Bare,
        &Unicast(socket),
        |()| Ok(directed.sender()),
        rows,
        start,
    )
    .await
}

/// A `cot`, `geochat` or `broadcast` flow: its receivers, then its senders, which send in the
/// window.
async fn reports<S: Sockets>(
    flow: &FlowPlan,
    job: &GroupReports,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    let receivers = report_receivers(&job.reach, sockets)
        .await
        .map_err(TrafficError::Socket)?;
    let senders = try_join_all(job.senders.iter().map(|&(node, _)| {
        let at = Endpoint::eud(node);
        async move {
            match job.reach {
                Reach::Group { .. } => sockets.multicast(at, Marking::Unmarked).await,
                Reach::Broadcast { .. } => sockets.broadcast_sender(at).await,
            }
        }
    }))
    .await
    .map_err(TrafficError::Socket)?;
    let from: Vec<(NodeId, Ipv4Addr)> = job
        .senders
        .iter()
        .map(|&(node, _)| (node, eud_address(node)))
        .collect();
    let receive = receivers.iter().map(|&(node, ref socket)| {
        let receiving = Receiving {
            by: node,
            framing: Framing::Bare,
            from: &from,
        };
        receive_group(flow, receiving, socket, rows, start)
    });
    let send = senders
        .iter()
        .zip(&job.senders)
        .map(|(socket, &(node, phase))| {
            let target = match job.reach {
                Reach::Group { group, .. } => group,
                Reach::Broadcast { .. } => SocketAddrV4::new(MESH_BROADCAST, socket.port()),
            };
            let sending = Sending {
                from: node,
                to: Destination::Group,
                target,
                first: flow.start.saturating_add(phase),
            };
            let schedule = Schedule::from(job.every);
            send_datagrams(flow, sending, schedule, job.size, socket, rows, start)
        });
    receive_and_send(receive, send).await
}

/// The receivers of a reports flow, each with its EUD's node: a group's, as each EUD's IGMP says, or
/// the broadcasts', each a packet socket.
async fn report_receivers<S: Sockets>(
    reach: &Reach,
    sockets: &S,
) -> Result<Vec<(NodeId, S::Group)>, SocketError> {
    match reach {
        Reach::Group { group, receivers } => {
            try_join_all(receivers.iter().map(|&(node, membership)| {
                sockets
                    .group(Endpoint::eud(node), *group, membership)
                    .map_ok(move |socket| (node, socket))
            }))
            .await
        }
        Reach::Broadcast { receivers } => {
            try_join_all(receivers.iter().map(|&node| {
                sockets
                    .broadcast_receiver(Endpoint::eud(node))
                    .map_ok(move |socket| (node, socket))
            }))
            .await
        }
    }
}

/// Where a received datagram carries the flow's header.
#[derive(Debug, Clone, Copy)]
enum Framing {
    /// At its start.
    Bare,
    /// After its RTP header.
    Rtp,
}

impl Framing {
    /// Where the header starts.
    const fn header_at(self) -> usize {
        match self {
            Self::Bare => 0,
            Self::Rtp => RTP_HEADER,
        }
    }
}

/// How a group's receiver records what it gets: as `by`'s, framed so, from one of the senders
/// `from`, each with its address.
#[derive(Debug, Clone, Copy)]
struct Receiving<'a> {
    by: NodeId,
    framing: Framing,
    from: &'a [(NodeId, Ipv4Addr)],
}

/// Records every datagram of the flow that reaches a group's receiver from one of its senders,
/// until the run stops.
async fn receive_group<G: Group>(
    flow: &FlowPlan,
    receiving: Receiving<'_>,
    socket: &G,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    let sender_of = |source| {
        receiving
            .from
            .iter()
            .find(|&&(_, at)| at == source)
            .map(|&(sender, _)| sender)
            .ok_or_else(|| LeftOut::UnknownSender {
                flow: flow.name.clone(),
                by: receiving.by,
                from: source,
            })
    };
    receive_each(
        flow,
        receiving.by,
        receiving.framing,
        socket,
        sender_of,
        rows,
        start,
    )
    .await
}

/// A `ptt` flow: its listeners, then its talkers, who talk in the window.
async fn talk<S: Sockets>(
    flow: &FlowPlan,
    job: &Talks,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    let media = job.talkgroup.rtp();
    let listeners = try_join_all(
        job.listeners
            .iter()
            .map(|&node| sockets.group(Endpoint::node(node), media, Membership::Joins)),
    )
    .await
    .map_err(TrafficError::Socket)?;
    let talker = |&(node, rtp): &(NodeId, RtpStart)| {
        sockets
            .multicast(Endpoint::node(node), Marking::Cs6)
            .map_ok(move |socket| Talker {
                node,
                socket,
                rtp,
                sequence: rtp.sequence,
                frames: 0,
                packets: 0,
            })
    };
    // The first talker apart, so that the talkers stay a `NonEmpty`, all made at once.
    let (first, rest) = try_join(
        talker(job.talkers.first()),
        try_join_all(job.talkers[1..].iter().map(talker)),
    )
    .await
    .map_err(TrafficError::Socket)?;
    let mut talkers = NonEmpty::new(first);
    talkers.extend(rest);
    let from: Vec<(NodeId, Ipv4Addr)> = job
        .talkers
        .iter()
        .map(|&(node, _)| (node, node.management_ip()))
        .collect();
    let receive = listeners.iter().zip(&job.listeners).map(|(socket, &node)| {
        let receiving = Receiving {
            by: node,
            framing: Framing::Rtp,
            from: &from,
        };
        receive_group(flow, receiving, socket, rows, start)
    });
    receive_and_send(receive, [send_talkspurts(flow, job, talkers, rows, start)]).await
}

/// A talker as it talks: its node, its socket, where its RTP starts, its next RTP sequence number,
/// the frames it has sent and the packets of them its kernel took.
#[derive(Debug)]
struct Talker<D> {
    node: NodeId,
    socket: D,
    rtp: RtpStart,
    /// From its first, one more each frame, wrapping as RTP's does (RFC 3550 §5.1).
    sequence: u16,
    frames: u32,
    packets: u32,
}

/// Sends the flow's talkspurts from the window's start until its end (ADR-121): turn k, k periods
/// after the window opens, is talker k mod n's, a burst of frames every [`FRAME`], with a report
/// after its first frame and after every [`FRAMES_PER_REPORT`]th.
async fn send_talkspurts<D: Datagram>(
    flow: &FlowPlan,
    job: &Talks,
    mut talkers: NonEmpty<Talker<D>>,
    rows: &Rows,
    start: Instant,
) -> Result<(), RecorderError<TrafficError>> {
    let (media, control) = (job.talkgroup.rtp(), job.talkgroup.rtcp());
    let turns = Schedule::from(job.timing.every());
    let end = Deadline::after(start, flow.end);
    let (mut sent, mut late, mut refused) = (0_u64, 0_u64, 0_u64);
    // Turn k is talker k mod n's: the turns come one after another, each with the next talker.
    let order = (0..talkers.len()).cycle();
    for ((_, turn_at), i) in turns
        .due_from(Deadline::after(start, flow.start), end)
        .zip(order)
    {
        let talker = &mut talkers[i];
        // Until the burst ends or the window closes, whichever is first.
        let until = Deadline::after(turn_at, job.timing.burst().get()).min(end);
        for (frame, due) in FRAME_SCHEDULE.due_from(Deadline::At(turn_at), until) {
            sleep_until(due).await;
            if Instant::now().saturating_duration_since(due) > FRAME {
                late = late.saturating_add(1);
            }
            let t = since(start);
            let since_flow = due
                .saturating_duration_since(start)
                .saturating_sub(flow.start);
            let seq = u64::from(talker.frames);
            let datagram = PttDatagram::new(
                Rtp {
                    talkspurt: if frame == 0 {
                        Talkspurt::Starts
                    } else {
                        Talkspurt::Goes
                    },
                    sequence: talker.sequence,
                    timestamp: rtp_timestamp(talker.rtp.timestamp, since_flow),
                    ssrc: talker.rtp.ssrc,
                },
                Header {
                    flow: flow.index,
                    seq,
                    sent: t,
                },
            );
            talker.frames = talker.frames.saturating_add(1);
            talker.sequence = talker.sequence.wrapping_add(1);
            match talker.socket.send_to(datagram.as_bytes(), media).await {
                Ok(()) => {
                    sent = sent.saturating_add(1);
                    talker.packets = talker.packets.saturating_add(1);
                    let row = Row::Datagram(records::Datagram {
                        t,
                        event: DatagramEvent::Sent {
                            to: Destination::Group,
                        },
                        sender: talker.node,
                        seq,
                        bytes: RTP_DATAGRAM,
                    });
                    rows.send((flow.index, row)).await?;
                }
                Err(error) => {
                    refused = refused.saturating_add(1);
                    debug!(flow = %flow.name, sender = %talker.node, seq, %error, "frame refused");
                }
            }
            if frame.checked_rem(FRAMES_PER_REPORT) == Some(0) {
                report(flow, control, talker, start).await;
            }
        }
    }
    info!(flow = %flow.name, sent, late, refused, "the flow's window closed");
    Ok(())
}

/// Sends `talker`'s RTCP report to the talkgroup's `control` group, now.
async fn report<D: Datagram>(
    flow: &FlowPlan,
    control: SocketAddrV4,
    talker: &Talker<D>,
    start: Instant,
) {
    let now = since(start);
    let report = Report {
        ssrc: talker.rtp.ssrc,
        node: talker.node,
        at: now,
        timestamp: rtp_timestamp(talker.rtp.timestamp, now.saturating_sub(flow.start)),
        packets: talker.packets,
        octets: talker.packets.saturating_mul(u32::from(OPUS_PAYLOAD)),
    };
    if let Err(error) = talker.socket.send_to(&report.packet(), control).await {
        debug!(flow = %flow.name, sender = %talker.node, %error, "report refused");
    }
}

/// A stream flow: its listener, the bytes it counts each second, and its sender.
async fn stream<S: Sockets>(
    flow: &FlowPlan,
    directed: Directed,
    cap: Option<Rate>,
    sockets: &S,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    let listener = sockets
        .listen(Endpoint::eud(directed.receiver()))
        .await
        .map_err(TrafficError::Socket)?;
    let target = SocketAddrV4::new(eud_address(directed.receiver()), listener.port());
    // Atomic only to be `Send`, as the flows' work is a task of their runtime (ADR-157 item 3): its
    // readers and its count share the task, and it orders nothing else (`Relaxed`).
    let received = AtomicU64::new(0);
    let accept = accept_each(flow, &listener, |stream| read_all(stream, &received)).err_into();
    let count = count_each_second(flow, directed, &received, rows, start);
    let send = until_failure([send_stream(
        flow, directed, cap, sockets, target, rows, start,
    )]);
    tokio::try_join!(accept, count, send).map(|(never, _, _)| never)
}

/// Takes every connection to the flow's `listener` and has `serve` serve each, all at once, until
/// the run stops. `serve` returns its future rather than being an `AsyncFn`, whose future rustc
/// cannot prove `Send` (as for [`Receiver`]).
async fn accept_each<L: Listener, F: Future<Output = ()>>(
    flow: &FlowPlan,
    listener: &L,
    serve: impl Fn(L::Stream) -> F,
) -> Result<Infallible, TrafficError> {
    let mut serving = FuturesUnordered::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let stream = accepted.map_err(|source| TrafficError::Accept {
                    flow: flow.name.clone(),
                    source,
                })?;
                serving.push(serve(stream));
            }
            Some(()) = serving.next() => {}
        }
    }
}

/// Counts what `stream` brings into `received` until it closes.
async fn read_all<R: AsyncRead + Unpin>(mut stream: R, received: &AtomicU64) {
    let mut buffer = vec![0; GREEDY_CHUNK];
    while let Ok(length @ 1..) = stream.read(&mut buffer).await {
        received.update(Ordering::Relaxed, Ordering::Relaxed, |bytes| {
            bytes.saturating_add(count_of(length))
        });
    }
}

/// Each second from the window's start, the bytes received in that second; after the window,
/// only seconds in which bytes still arrived.
async fn count_each_second(
    flow: &FlowPlan,
    directed: Directed,
    received: &AtomicU64,
    rows: &Rows,
    start: Instant,
) -> Result<Infallible, RecorderError<TrafficError>> {
    let Deadline::At(first) = Deadline::after(start, flow.start.saturating_add(COUNT_PERIOD))
    else {
        // A first count that never comes: none ever does.
        return future::pending().await;
    };
    let mut ticks = ticks(first, COUNT_PERIOD);
    loop {
        let tick = ticks.tick().await;
        let t = tick.saturating_duration_since(start);
        let bytes = received.swap(0, Ordering::Relaxed);
        if t > flow.end && bytes == 0 {
            continue;
        }
        let row = Row::Stream {
            t,
            event: StreamEvent::Received { bytes },
            sender: directed.sender(),
            receiver: directed.receiver(),
        };
        rows.send((flow.index, row)).await?;
    }
}

/// Connects and writes from the window's start until its end, connecting again [`RETRY`] after a
/// failure.
async fn send_stream<S: Sockets>(
    flow: &FlowPlan,
    directed: Directed,
    cap: Option<Rate>,
    sockets: &S,
    target: SocketAddrV4,
    rows: &Rows,
    start: Instant,
) -> Result<(), RecorderError<TrafficError>> {
    let end = Deadline::after(start, flow.end);
    let from = Endpoint::eud(directed.sender());
    let row = |event| Row::Stream {
        t: since(start),
        event,
        sender: directed.sender(),
        receiver: directed.receiver(),
    };
    loop {
        let tried = Instant::now();
        if end.has_come(tried) {
            return Ok(());
        }
        let connected = tokio::select! {
            connected = timeout(CONNECT_TIMEOUT, sockets.connect(from, target)) => connected,
            () = end.reached() => return Ok(()),
        };
        let retry_from = match connected {
            Ok(Ok(mut stream)) => {
                rows.send((flow.index, row(StreamEvent::Connected))).await?;
                let failure = tokio::select! {
                    error = write_until_failure(&mut stream, cap) => error,
                    () = end.reached() => {
                        // The window closed: the connection ends cleanly, and so does the flow.
                        drop(stream.shutdown().await);
                        let closed = row(StreamEvent::Closed(CloseReason::FlowEnded));
                        rows.send((flow.index, closed)).await?;
                        return Ok(());
                    }
                };
                let closed = row(StreamEvent::Closed(close_reason(&failure)));
                rows.send((flow.index, closed)).await?;
                Instant::now()
            }
            Ok(Err(error)) => {
                debug!(flow = %flow.name, %error, "connection refused");
                tried
            }
            Err(_) => {
                debug!(flow = %flow.name, "connection timed out");
                tried
            }
        };
        Deadline::after(retry_from, RETRY).reached().await;
    }
}

/// Writes into `stream` as fast as it takes, or at `cap`, until a write fails.
async fn write_until_failure<W: AsyncWrite + Unpin>(
    stream: &mut W,
    cap: Option<Rate>,
) -> io::Error {
    match cap {
        None => {
            let chunk = vec![0; GREEDY_CHUNK];
            loop {
                if let Err(error) = stream.write_all(&chunk).await {
                    return error;
                }
            }
        }
        Some(cap) => {
            let chunk = vec![0; usize::from(FULL_SEGMENT)];
            let schedule = Schedule::at_rate(cap, FULL_SEGMENT_BYTES);
            for (_, due) in schedule.due_from(Deadline::At(Instant::now()), Deadline::Never) {
                sleep_until(due).await;
                if let Err(error) = stream.write_all(&chunk).await {
                    return error;
                }
            }
            // A cap so low that no further chunk is due in any run: the connection idles.
            future::pending().await
        }
    }
}

/// Why a connection closed whose write failed with `error`.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "io::ErrorKind is std's and grows; any other kind is an io-error"
)]
fn close_reason(error: &io::Error) -> CloseReason {
    match error.kind() {
        io::ErrorKind::ConnectionReset => CloseReason::Reset,
        io::ErrorKind::ConnectionAborted => CloseReason::Aborted,
        io::ErrorKind::BrokenPipe => CloseReason::BrokenPipe,
        io::ErrorKind::TimedOut => CloseReason::TimedOut,
        io::ErrorKind::HostUnreachable => CloseReason::HostUnreachable,
        io::ErrorKind::NetworkUnreachable => CloseReason::NetworkUnreachable,
        io::ErrorKind::WriteZero => CloseReason::ClosedByPeer,
        _ => CloseReason::IoError,
    }
}

/// `length` bytes as a count: no target has a `usize` wider than a `u64` (asserted), so none is
/// lost.
#[expect(
    clippy::as_conversions,
    reason = "usize to u64 widens (asserted below); std has no From for it"
)]
const fn count_of(length: usize) -> u64 {
    const { assert!(usize::BITS <= u64::BITS) };
    length as u64
}

/// `bytes` as a length in memory: no target has a `usize` narrower than a `u32` (asserted), so
/// none is lost.
#[expect(
    clippy::as_conversions,
    reason = "u32 to usize widens (asserted below); std has no From for it"
)]
const fn length_of(bytes: u32) -> usize {
    const { assert!(usize::BITS >= u32::BITS) };
    bytes as usize
}

/// The run's flows on a thread of their own, with a runtime of its own (ADR-110), their sockets
/// made in their endpoints' namespaces, their rows in the run's directory.
#[derive(Debug)]
pub(crate) struct ThreadedTraffic {
    flows: Vec<FlowPlan>,
    dir: RunDir,
}

impl ThreadedTraffic {
    /// `flows`, of a run of `setting`, written into `dir`.
    #[must_use]
    pub(crate) fn new(flows: &[(FlowIndex, Flow)], setting: &Setting, dir: RunDir) -> Self {
        Self {
            flows: FlowPlan::of(flows.iter().map(|(index, flow)| (*index, flow)), setting),
            dir,
        }
    }
}

impl ThreadedRecorder for ThreadedTraffic {
    type Error = TrafficError;

    /// Makes the flows' files and starts their thread.
    fn spawn(
        &self,
        start: Instant,
        entrances: &Entrances,
    ) -> Result<Threaded<TrafficError>, RecorderError<TrafficError>> {
        let (rows, writer) = rows::start(&self.dir.flows(), &self.flows)?;
        let flows = self.flows.clone();
        let sockets = NetnsSockets::new(entrances);
        let start = start.into_std();
        Ok(Threaded::spawn("flows", writer, async move {
            play(&flows, &sockets, &rows, Instant::from_std(start)).await
        })?)
    }
}

/// Why the run's traffic failed, beyond what every recorder shares ([`RecorderError`]).
#[derive(Debug, Error)]
pub enum TrafficError {
    /// A flow's socket could not be made.
    #[error("a flow's socket")]
    Socket(#[source] SocketError),
    /// A flow's receiver could not receive.
    #[error("flow {flow} cannot receive")]
    Receive {
        /// The flow.
        flow: FlowName,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A stream flow's listener could not take a connection.
    #[error("flow {flow} cannot take a connection")]
    Accept {
        /// The flow.
        flow: FlowName,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A session flow's certificates or configurations could not be made.
    #[error("a session flow's TLS")]
    Tls(#[source] TlsSetupError),
}

impl WorkError for TrafficError {
    fn kind(&self) -> &'static str {
        match self {
            Self::Socket(e) => e.kind(),
            Self::Receive { .. } => "flow-receive-failed",
            Self::Accept { .. } => "flow-accept-failed",
            Self::Tls(e) => e.kind(),
        }
    }
}

#[cfg(test)]
mod fake_net;
#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
