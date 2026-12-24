// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Traffic (08 §2.4, ADR-092, ADR-110): which flows run, between which nodes, under which name and
//! when. Flows that start on an end-user device run in its namespace (08 §2.1), so their nodes
//! need an `eud`. The generators (S2.10) add each kind's rates, sizes and timing: `probe` and
//! `bulk` have theirs; `ptt` its bursts.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use serde::de::{self, Deserializer, Unexpected, Visitor};
use skein_common::config::NodeId;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::events::Capabilities;
use super::values::{NAME_MAX_BYTES, is_word_list};
use crate::units::{PositiveSeconds, Rate, Seconds};

/// A traffic kind. The text form is its name in a scenario file (`kind = "…"`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(crate) enum TrafficKind {
    /// [`Traffic::Ptt`].
    #[strum(to_string = "ptt")]
    Ptt,
    /// [`Traffic::Cot`].
    #[strum(to_string = "cot")]
    Cot,
    /// [`Traffic::Geochat`].
    #[strum(to_string = "geochat")]
    Geochat,
    /// [`Traffic::VideoSource`].
    #[strum(to_string = "video_source")]
    VideoSource,
    /// [`Traffic::VideoSubscribe`].
    #[strum(to_string = "video_subscribe")]
    VideoSubscribe,
    /// [`Traffic::Bulk`].
    #[strum(to_string = "bulk")]
    Bulk,
    /// [`Traffic::Internet`].
    #[strum(to_string = "internet")]
    Internet,
    /// [`Traffic::TcpTls`].
    #[strum(to_string = "tcp_tls")]
    TcpTls,
    /// [`Traffic::Probe`].
    #[strum(to_string = "probe")]
    Probe,
}

impl TextForm for TrafficKind {
    const WHAT: &'static str = "traffic kind";
}

/// How often a probe sends: 50 packets a second (T3, 08 §3), one every 20 ms.
pub(crate) const PROBE_INTERVAL: Duration = Duration::from_millis(20);
/// A probe packet's UDP payload, 64 bytes (ADR-110): small, so the probe barely loads the path it
/// measures.
pub(crate) const PROBE_SIZE: DatagramSize = DatagramSize(64);

/// The generators' header at the start of every datagram (ADR-110): the smallest datagram.
pub(crate) const DATAGRAM_HEADER_BYTES: u16 = 24;
/// The largest datagram: one 1500-byte frame on `bat0` (04 §4.3), less the IPv4 (20 B) and UDP
/// (8 B) headers, so no datagram is fragmented.
pub(crate) const DATAGRAM_MAX_BYTES: u16 = 1472;

/// A UDP datagram's payload, [`DATAGRAM_HEADER_BYTES`] to [`DATAGRAM_MAX_BYTES`] bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub(crate) struct DatagramSize(u16);

/// A datagram size outside [`DATAGRAM_HEADER_BYTES`]–[`DATAGRAM_MAX_BYTES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error(
    "a datagram is {DATAGRAM_HEADER_BYTES}–{DATAGRAM_MAX_BYTES} bytes (one 1500-byte frame), \
     got {0}"
)]
pub(crate) struct DatagramSizeError(i64);

impl DatagramSize {
    /// The payload's bytes.
    #[must_use]
    pub(crate) const fn get(self) -> u16 {
        self.0
    }
}

impl TryFrom<i64> for DatagramSize {
    type Error = DatagramSizeError;

    fn try_from(n: i64) -> Result<Self, Self::Error> {
        u16::try_from(n)
            .ok()
            .filter(|n| (DATAGRAM_HEADER_BYTES..=DATAGRAM_MAX_BYTES).contains(n))
            .map(Self)
            .ok_or(DatagramSizeError(n))
    }
}

impl fmt::Display for DatagramSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} B", self.0)
    }
}

/// The longest flow name: its CSV file `<name>.csv` is one path component, `NAME_MAX` on Linux.
const FLOW_NAME_MAX_BYTES: usize = NAME_MAX_BYTES - ".csv".len();

/// A flow's name: lowercase letters and digits in words joined by single hyphens, as a scenario's,
/// at most 251 bytes (`NAME_MAX` less `.csv`). It names the flow's CSV file (ADR-110).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct FlowName(String);

/// A flow name that is not a lowercase, hyphenated word list, or too long.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a flow name is lowercase letters and digits in words joined by single hyphens, \
     at most {FLOW_NAME_MAX_BYTES} bytes: {0:?}"
)]
pub struct FlowNameError(String);

impl FlowName {
    /// The name.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    /// The name of a flow without one: its kind with hyphens for underscores, and its position
    /// among the scenario's flows, from 1 (`probe-1`, `tcp-tls-4`).
    fn default_for(kind: TrafficKind, position: usize) -> Self {
        let kind: &'static str = kind.into();
        Self(format!("{}-{position}", kind.replace('_', "-")))
    }
}

impl TryFrom<String> for FlowName {
    type Error = FlowNameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.len() <= FLOW_NAME_MAX_BYTES && is_word_list(&name) {
            Ok(Self(name))
        } else {
            Err(FlowNameError(name))
        }
    }
}

impl fmt::Display for FlowName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// When a flow runs (ADR-110): from `start`, for a time or until the end of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FlowWindow {
    start: Duration,
    length: FlowLength,
}

/// How long a flow runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlowLength {
    /// Until the end of the run.
    UntilTheEnd,
    /// For this long, or until the end of the run if that comes first.
    For(PositiveSeconds),
}

impl FlowWindow {
    /// From `start` for `length`.
    #[must_use]
    pub(crate) const fn new(start: Duration, length: FlowLength) -> Self {
        Self { start, length }
    }

    /// When the flow starts, from the start of the run.
    #[must_use]
    pub(crate) const fn start(self) -> Duration {
        self.start
    }

    /// When it ends in a run of `duration`: after its length, or with the run.
    #[must_use]
    pub(crate) fn end(self, duration: Duration) -> Duration {
        match self.length {
            FlowLength::UntilTheEnd => duration,
            FlowLength::For(length) => self.start.saturating_add(length.get()).min(duration),
        }
    }
}

/// Nothing for a whole run; otherwise when it starts and how long it lasts.
impl fmt::Display for FlowWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.start.is_zero() {
            write!(f, ", from {} s", self.start.as_secs_f64())?;
        }
        match (self.start.is_zero(), self.length) {
            (_, FlowLength::UntilTheEnd) => Ok(()),
            (true, FlowLength::For(length)) => write!(f, ", for {} s", length.get().as_secs_f64()),
            (false, FlowLength::For(length)) => write!(f, " for {} s", length.get().as_secs_f64()),
        }
    }
}

/// A flow of a run: what runs, under which name, and when (ADR-110).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    name: FlowName,
    window: FlowWindow,
    traffic: Traffic,
}

impl Flow {
    /// Its name, unique in the scenario.
    #[must_use]
    pub(crate) const fn name(&self) -> &FlowName {
        &self.name
    }

    /// When it runs.
    #[must_use]
    pub(crate) const fn window(&self) -> FlowWindow {
        self.window
    }

    /// What runs.
    #[must_use]
    pub(crate) const fn traffic(&self) -> &Traffic {
        &self.traffic
    }
}

impl fmt::Display for Flow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}{}", self.name, self.traffic, self.window)
    }
}

/// The transport of a bulk flow. The text form is its name in a scenario file
/// (`protocol = "…"`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Deserialize,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[serde(try_from = "String")]
pub(crate) enum Transport {
    /// TCP.
    #[strum(to_string = "tcp")]
    Tcp,
    /// UDP.
    #[strum(to_string = "udp")]
    Udp,
}

impl TextForm for Transport {
    const WHAT: &'static str = "protocol";
}

impl TryFrom<String> for Transport {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// What a bulk flow sends (ADR-110).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum BulkLoad {
    /// TCP, as fast as it goes, or no faster than `cap`.
    Tcp {
        /// The most it sends, if capped.
        cap: Option<Rate>,
    },
    /// UDP datagrams of `size` at `rate`.
    Udp {
        /// The rate of its payload.
        rate: Rate,
        /// Each datagram's payload.
        size: DatagramSize,
    },
}

// A rate is finite (`Rate`), so the load is equal to itself.
impl Eq for BulkLoad {}

impl fmt::Display for BulkLoad {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tcp { cap: None } => f.write_str("tcp"),
            Self::Tcp { cap: Some(cap) } => write!(f, "tcp at most {cap}"),
            Self::Udp { rate, size } => write!(f, "udp {rate} in datagrams of {size}"),
        }
    }
}

/// Lowest talkgroup (04 §9: talkgroup n → RTP 239.73.16.n).
const TALKGROUP_MIN: u8 = 1;
/// Highest talkgroup (04 §9, 07 §7.1: 16 talkgroups).
const TALKGROUP_MAX: u8 = 16;

/// A PTT talkgroup, 1–16 (04 §9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub(crate) struct Talkgroup(u8);

/// A talkgroup outside 1–16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a talkgroup is {TALKGROUP_MIN}–{TALKGROUP_MAX}, got {0}")]
pub(crate) struct TalkgroupError(i64);

impl Talkgroup {
    /// The talkgroup's number.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn get(self) -> u8 {
        self.0
    }
}

impl TryFrom<i64> for Talkgroup {
    type Error = TalkgroupError;

    fn try_from(n: i64) -> Result<Self, Self::Error> {
        u8::try_from(n)
            .ok()
            .filter(|n| (TALKGROUP_MIN..=TALKGROUP_MAX).contains(n))
            .map(Self)
            .ok_or(TalkgroupError(n))
    }
}

impl fmt::Display for Talkgroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TG{}", self.0)
    }
}

/// Distinct nodes, at least one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NodeSet(BTreeSet<NodeId>);

impl fmt::Display for NodeSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, node) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{node}")?;
        }
        Ok(())
    }
}

/// Where a TLS session goes, as a scenario writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Destination {
    /// A node's EUD.
    Node(NodeId),
    /// The TLS test server of the "internet" namespace (08 §2.1), through a gateway.
    Internet,
}

impl<'de> Deserialize<'de> for Destination {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DestinationVisitor;

        impl Visitor<'_> for DestinationVisitor {
            type Value = Destination;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a node ID, or \"internet\"")
            }

            #[expect(
                clippy::map_err_ignore,
                reason = "serde's errors take no source; invalid_value names the value and what is expected"
            )]
            fn visit_i64<E: de::Error>(self, n: i64) -> Result<Destination, E> {
                NodeId::try_from(n)
                    .map(Destination::Node)
                    .map_err(|_| E::invalid_value(Unexpected::Signed(n), &self))
            }

            fn visit_str<E: de::Error>(self, s: &str) -> Result<Destination, E> {
                match s {
                    "internet" => Ok(Destination::Internet),
                    _ => Err(E::invalid_value(Unexpected::Str(s), &self)),
                }
            }
        }

        deserializer.deserialize_any(DestinationVisitor)
    }
}

/// How a PTT flow talks: bursts of `burst`, one starting every `every`, which is longer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PttTiming {
    burst: PositiveSeconds,
    every: PositiveSeconds,
}

impl PttTiming {
    /// Bursts of `burst` every `every`; `None` unless the burst is the shorter.
    #[must_use]
    pub(crate) fn new(burst: PositiveSeconds, every: PositiveSeconds) -> Option<Self> {
        (burst < every).then_some(Self { burst, every })
    }

    /// How long each burst lasts.
    #[must_use]
    pub(crate) const fn burst(self) -> Duration {
        self.burst.get()
    }

    /// How often a burst starts.
    #[must_use]
    pub(crate) const fn every(self) -> Duration {
        self.every.get()
    }
}

/// A flow from one node's EUD to another's: two different nodes, in this direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Directed {
    from: NodeId,
    to: NodeId,
}

impl Directed {
    /// From `from` to `to`; `None` if they are the same node.
    #[must_use]
    pub(crate) fn new(from: NodeId, to: NodeId) -> Option<Self> {
        (from != to).then_some(Self { from, to })
    }

    /// The sending end.
    #[must_use]
    pub(crate) const fn sender(self) -> NodeId {
        self.from
    }

    /// The receiving end.
    #[must_use]
    pub(crate) const fn receiver(self) -> NodeId {
        self.to
    }
}

impl fmt::Display for Directed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "from node {} to node {}", self.from, self.to)
    }
}

/// TCP + TLS sessions (T25): to another node's EUD, or to the internet through a gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TlsSessions {
    /// Between two EUDs.
    ToNode(Directed),
    /// To the TLS test server of the "internet" namespace (08 §2.1).
    ToInternet {
        /// The client.
        from: NodeId,
    },
}

impl fmt::Display for TlsSessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ToNode(directed) => write!(f, "{directed}"),
            Self::ToInternet { from } => write!(f, "from node {from} to the internet"),
        }
    }
}

/// What a flow sends, between which nodes. Each kind's rates, sizes and timing arrive with its
/// generator (S2.10a: `probe`, `bulk`; S2.10b: `cot`, `geochat`, `ptt`; S2.10c: `tcp_tls`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Traffic {
    /// Voice bursts on a talkgroup, the talkers taking turns (pttd's `POST /ptt` test hook, 07 §7).
    Ptt {
        /// The talkgroup.
        talkgroup: Talkgroup,
        /// Who talks.
        talkers: NodeSet,
        /// How long and how often.
        timing: PttTiming,
    },
    /// CoT situational awareness from these nodes' EUDs.
    Cot {
        /// The senders.
        from: NodeSet,
    },
    /// `GeoChat` messages from these nodes' EUDs.
    Geochat {
        /// The senders.
        from: NodeSet,
    },
    /// The node's camera (videod; `videotestsrc` in the simulator).
    VideoSource {
        /// The node.
        node: NodeId,
    },
    /// A node's EUD opens `rtsp://10.73.255.254:8554/skein-<source>` (07 §7.2).
    VideoSubscribe {
        /// The viewer.
        node: NodeId,
        /// The node whose camera it watches.
        source: NodeId,
    },
    /// Bulk data from one EUD to another.
    Bulk {
        /// Between which EUDs.
        directed: Directed,
        /// What it sends.
        load: BulkLoad,
    },
    /// An EUD's internet traffic through a gateway.
    Internet {
        /// The sender.
        from: NodeId,
    },
    /// TCP + TLS sessions (T25).
    TcpTls(TlsSessions),
    /// [`PROBE_SIZE`] datagrams every [`PROBE_INTERVAL`] from one EUD to another, whose gaps show
    /// a reroute (T3).
    Probe(Directed),
}

impl Traffic {
    /// The flow's kind.
    #[must_use]
    pub(crate) const fn kind(&self) -> TrafficKind {
        match self {
            Self::Ptt { .. } => TrafficKind::Ptt,
            Self::Cot { .. } => TrafficKind::Cot,
            Self::Geochat { .. } => TrafficKind::Geochat,
            Self::VideoSource { .. } => TrafficKind::VideoSource,
            Self::VideoSubscribe { .. } => TrafficKind::VideoSubscribe,
            Self::Bulk { .. } => TrafficKind::Bulk,
            Self::Internet { .. } => TrafficKind::Internet,
            Self::TcpTls(_) => TrafficKind::TcpTls,
            Self::Probe(_) => TrafficKind::Probe,
        }
    }
}

impl fmt::Display for Traffic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::Ptt {
                talkgroup,
                talkers,
                timing,
            } => write!(
                f,
                "{kind} on {talkgroup}: talkers {talkers}, {} s every {} s",
                timing.burst().as_secs_f64(),
                timing.every().as_secs_f64()
            ),
            Self::Cot { from } | Self::Geochat { from } => write!(f, "{kind} from {from}"),
            Self::VideoSource { node } => write!(f, "{kind} on node {node}"),
            Self::VideoSubscribe { node, source } => {
                write!(f, "{kind}: node {node} watches node {source}")
            }
            Self::Bulk { directed, load } => write!(f, "{kind} {directed}, {load}"),
            Self::Internet { from } => write!(f, "{kind} from node {from}"),
            Self::TcpTls(sessions) => write!(f, "{kind} {sessions}"),
            Self::Probe(directed) => write!(
                f,
                "{kind} {directed}, {PROBE_SIZE} every {} ms",
                PROBE_INTERVAL.as_millis()
            ),
        }
    }
}

/// A `[[traffic]]` table as serde reads it: the kind, then the fields of that kind. The names are
/// [`TrafficKind`]'s text forms (a test reads every kind). Every kind also takes `name`,
/// `start_s` and `duration_s` (ADR-110); each table has them, as each event has its `at_s`, since
/// serde's `flatten` would let unknown keys through.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum RawTraffic {
    Ptt(RawPtt),
    Cot(FromMany),
    Geochat(FromMany),
    VideoSource(OnNode),
    VideoSubscribe(Subscribe),
    Bulk(RawBulk),
    Internet(FromOne),
    TcpTls(Session),
    Probe(Between),
}

/// The fields every `[[traffic]]` table may have: a flow's name and window.
#[derive(Debug, Clone)]
struct RawWindow {
    name: Option<FlowName>,
    start_s: Option<Seconds>,
    duration_s: Option<PositiveSeconds>,
}

impl RawTraffic {
    /// The table's kind.
    const fn kind(&self) -> TrafficKind {
        match self {
            Self::Ptt(_) => TrafficKind::Ptt,
            Self::Cot(_) => TrafficKind::Cot,
            Self::Geochat(_) => TrafficKind::Geochat,
            Self::VideoSource(_) => TrafficKind::VideoSource,
            Self::VideoSubscribe(_) => TrafficKind::VideoSubscribe,
            Self::Bulk(_) => TrafficKind::Bulk,
            Self::Internet(_) => TrafficKind::Internet,
            Self::TcpTls(_) => TrafficKind::TcpTls,
            Self::Probe(_) => TrafficKind::Probe,
        }
    }

    /// The table's name and window fields.
    fn window(&self) -> RawWindow {
        macro_rules! of {
            ($t:expr) => {
                RawWindow {
                    name: $t.name.clone(),
                    start_s: $t.start_s,
                    duration_s: $t.duration_s,
                }
            };
        }
        match self {
            Self::Ptt(t) => of!(t),
            Self::Cot(t) | Self::Geochat(t) => of!(t),
            Self::VideoSource(t) => of!(t),
            Self::VideoSubscribe(t) => of!(t),
            Self::Bulk(t) => of!(t),
            Self::Internet(t) => of!(t),
            Self::TcpTls(t) => of!(t),
            Self::Probe(t) => of!(t),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawPtt {
    name: Option<FlowName>,
    start_s: Option<Seconds>,
    duration_s: Option<PositiveSeconds>,
    talkgroup: Talkgroup,
    talkers: Vec<NodeId>,
    burst_s: PositiveSeconds,
    every_s: PositiveSeconds,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FromMany {
    name: Option<FlowName>,
    start_s: Option<Seconds>,
    duration_s: Option<PositiveSeconds>,
    from: Vec<NodeId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FromOne {
    name: Option<FlowName>,
    start_s: Option<Seconds>,
    duration_s: Option<PositiveSeconds>,
    from: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OnNode {
    name: Option<FlowName>,
    start_s: Option<Seconds>,
    duration_s: Option<PositiveSeconds>,
    node: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Subscribe {
    name: Option<FlowName>,
    start_s: Option<Seconds>,
    duration_s: Option<PositiveSeconds>,
    node: NodeId,
    source: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Between {
    name: Option<FlowName>,
    start_s: Option<Seconds>,
    duration_s: Option<PositiveSeconds>,
    from: NodeId,
    to: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawBulk {
    name: Option<FlowName>,
    start_s: Option<Seconds>,
    duration_s: Option<PositiveSeconds>,
    from: NodeId,
    to: NodeId,
    protocol: Option<Transport>,
    rate_mbps: Option<Rate>,
    size_b: Option<DatagramSize>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Session {
    name: Option<FlowName>,
    start_s: Option<Seconds>,
    duration_s: Option<PositiveSeconds>,
    from: NodeId,
    to: Destination,
}

/// Why a flow cannot run as the scenario has it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum TrafficProblem {
    /// A node that is not one of the `[[nodes]]`.
    #[error("node {0} is not one of the [[nodes]]: events and traffic name nodes with a fixed ID")]
    NotANode(NodeId),
    /// A list of nodes that is empty.
    #[error("{0}: the list of nodes is empty")]
    NoNodes(TrafficKind),
    /// A node twice in one list.
    #[error("{kind}: node {node} is listed twice")]
    Repeated {
        /// The traffic kind.
        kind: TrafficKind,
        /// The node.
        node: NodeId,
    },
    /// A flow from a node to itself.
    #[error("{kind}: from node {node} to itself")]
    ToItself {
        /// The traffic kind.
        kind: TrafficKind,
        /// The node.
        node: NodeId,
    },
    /// A burst as long as its period, or longer.
    #[error("ptt: burst_s must be shorter than every_s")]
    BurstNotShorter,
    /// A flow at an EUD on a node without one.
    #[error("{kind}: node {node} has no eud")]
    NoEud {
        /// The traffic kind.
        kind: TrafficKind,
        /// The node.
        node: NodeId,
    },
    /// Internet traffic in a scenario without a gateway in every run.
    #[error(
        "{0}: the scenario has no gateway in every run (gateway.uplink_enabled = true on a \
         [[nodes]] entry or a group of a fixed count)"
    )]
    NoGateway(TrafficKind),
    /// A subscription to a node that is not a video source.
    #[error("video_subscribe: node {0} is not a video_source")]
    NotAVideoSource(NodeId),
    /// A second video source on one node.
    #[error("video_source: node {0} is already a video_source")]
    SecondVideoSource(NodeId),
    /// A flow that starts at or after the end of the run: it never runs.
    #[error(
        "starts at {} s, not before the end of the run ({} s)",
        start.as_secs_f64(),
        end.as_secs_f64()
    )]
    StartsAfterTheEnd {
        /// When.
        start: Duration,
        /// The run's duration.
        end: Duration,
    },
    /// A flow name that an earlier flow has, given or by default.
    #[error("flow name {0} is taken by an earlier flow")]
    NameTaken(FlowName),
    /// UDP bulk without its rate.
    #[error("bulk over udp needs rate_mbps")]
    UdpWithoutRate,
    /// UDP bulk without its datagram size.
    #[error("bulk over udp needs size_b, the datagram's payload")]
    UdpWithoutSize,
    /// A datagram size on TCP bulk, which has no datagrams.
    #[error("bulk over tcp sends a stream: size_b is only for udp")]
    SizeWithTcp,
}

impl TrafficProblem {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NotANode(_) => "not-a-node",
            Self::NoNodes(_) => "no-nodes-listed",
            Self::Repeated { .. } => "node-repeated",
            Self::ToItself { .. } => "flow-to-itself",
            Self::BurstNotShorter => "burst-not-shorter",
            Self::NoEud { .. } => "no-eud",
            Self::NoGateway(_) => "no-gateway",
            Self::NotAVideoSource(_) => "not-a-video-source",
            Self::SecondVideoSource(_) => "second-video-source",
            Self::StartsAfterTheEnd { .. } => "flow-starts-after-the-end",
            Self::NameTaken(_) => "flow-name-taken",
            Self::UdpWithoutRate => "udp-without-rate",
            Self::UdpWithoutSize => "udp-without-size",
            Self::SizeWithTcp => "size-with-tcp",
        }
    }
}

/// Whether every run of the scenario has a gateway, which flows to the internet need (ADR-092).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gateways {
    /// A `[[nodes]]` entry or a group of a fixed count is one: every run has it.
    InEveryRun,
    /// None, or only in groups that take a share of the rest, which may be none.
    NotInEveryRun,
}

/// Turns raw flows into flows, checked against the scenario's nodes and its duration, `end`. Each
/// flow comes with an index of the caller's (its span); every problem is returned with its flow's
/// index. A flow without a name gets its default ([`FlowName`]); names are unique.
pub(super) fn check_traffic<I: Clone>(
    raw: Vec<(I, RawTraffic)>,
    nodes: &BTreeMap<NodeId, Capabilities>,
    gateways: Gateways,
    end: Duration,
) -> (Vec<Flow>, Vec<(I, TrafficProblem)>) {
    let mut sources = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut flows = Vec::new();
    let mut problems = Vec::new();
    let mut subscriptions = Vec::new();
    for (position, (index, raw)) in (1..).zip(raw) {
        let mut check = Check {
            nodes,
            problems: Vec::new(),
        };
        let RawWindow {
            name,
            start_s,
            duration_s,
        } = raw.window();
        let start: Duration = start_s.unwrap_or(Seconds::ZERO).into();
        if start >= end {
            check
                .problems
                .push(TrafficProblem::StartsAfterTheEnd { start, end });
        }
        let window = FlowWindow::new(
            start,
            duration_s.map_or(FlowLength::UntilTheEnd, FlowLength::For),
        );
        let kind = raw.kind();
        let traffic = check.flow(raw, gateways, &mut sources);
        let name = name.unwrap_or_else(|| FlowName::default_for(kind, position));
        if !names.insert(name.clone()) {
            check.problems.push(TrafficProblem::NameTaken(name.clone()));
        }
        if let Some(Traffic::VideoSubscribe { source, .. }) = &traffic {
            subscriptions.push((index.clone(), *source));
        }
        problems.extend(check.problems.into_iter().map(|p| (index.clone(), p)));
        flows.extend(traffic.map(|traffic| Flow {
            name,
            window,
            traffic,
        }));
    }
    // A source may come after its subscribers in the file.
    for (index, source) in subscriptions {
        if nodes.contains_key(&source) && !sources.contains(&source) {
            problems.push((index, TrafficProblem::NotAVideoSource(source)));
        }
    }
    (flows, problems)
}

/// Where a flow's node takes part: on the node itself, or at its EUD, which it then needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// On the node (PTT, a camera).
    Node,
    /// At the node's EUD, for a flow of this kind (08 §2.1).
    Eud(TrafficKind),
}

/// The checks of one flow, collecting its problems.
struct Check<'a> {
    nodes: &'a BTreeMap<NodeId, Capabilities>,
    problems: Vec<TrafficProblem>,
}

impl Check<'_> {
    /// The flow, or `None` if its shape is wrong (a problem was recorded).
    fn flow(
        &mut self,
        raw: RawTraffic,
        gateways: Gateways,
        sources: &mut BTreeSet<NodeId>,
    ) -> Option<Traffic> {
        let flow = match raw {
            RawTraffic::Ptt(p) => {
                let talkers = self.set(TrafficKind::Ptt, p.talkers, At::Node);
                let timing = PttTiming::new(p.burst_s, p.every_s);
                if timing.is_none() {
                    self.problems.push(TrafficProblem::BurstNotShorter);
                }
                Traffic::Ptt {
                    talkgroup: p.talkgroup,
                    talkers: talkers?,
                    timing: timing?,
                }
            }
            RawTraffic::Cot(c) => Traffic::Cot {
                from: self.set(TrafficKind::Cot, c.from, At::Eud(TrafficKind::Cot))?,
            },
            RawTraffic::Geochat(c) => Traffic::Geochat {
                from: self.set(TrafficKind::Geochat, c.from, At::Eud(TrafficKind::Geochat))?,
            },
            RawTraffic::VideoSource(v) => {
                self.node(v.node, At::Node);
                if !sources.insert(v.node) {
                    self.problems
                        .push(TrafficProblem::SecondVideoSource(v.node));
                }
                Traffic::VideoSource { node: v.node }
            }
            RawTraffic::VideoSubscribe(s) => {
                self.node(s.node, At::Eud(TrafficKind::VideoSubscribe));
                self.node(s.source, At::Node);
                Traffic::VideoSubscribe {
                    node: s.node,
                    source: s.source,
                }
            }
            RawTraffic::Bulk(b) => {
                let load = self.bulk_load(b.protocol, b.rate_mbps, b.size_b);
                Traffic::Bulk {
                    directed: self.directed(TrafficKind::Bulk, b.from, b.to)?,
                    load: load?,
                }
            }
            RawTraffic::Internet(i) => {
                self.internet(TrafficKind::Internet, i.from, gateways);
                Traffic::Internet { from: i.from }
            }
            RawTraffic::TcpTls(s) => Traffic::TcpTls(match s.to {
                Destination::Node(to) => {
                    TlsSessions::ToNode(self.directed(TrafficKind::TcpTls, s.from, to)?)
                }
                Destination::Internet => {
                    self.internet(TrafficKind::TcpTls, s.from, gateways);
                    TlsSessions::ToInternet { from: s.from }
                }
            }),
            RawTraffic::Probe(p) => {
                Traffic::Probe(self.directed(TrafficKind::Probe, p.from, p.to)?)
            }
        };
        Some(flow)
    }

    /// What a bulk flow sends: TCP unless `protocol` says UDP, which needs a rate and a size.
    fn bulk_load(
        &mut self,
        protocol: Option<Transport>,
        rate: Option<Rate>,
        size: Option<DatagramSize>,
    ) -> Option<BulkLoad> {
        match protocol.unwrap_or(Transport::Tcp) {
            Transport::Tcp => {
                if size.is_some() {
                    self.problems.push(TrafficProblem::SizeWithTcp);
                }
                Some(BulkLoad::Tcp { cap: rate })
            }
            Transport::Udp => {
                if rate.is_none() {
                    self.problems.push(TrafficProblem::UdpWithoutRate);
                }
                if size.is_none() {
                    self.problems.push(TrafficProblem::UdpWithoutSize);
                }
                Some(BulkLoad::Udp {
                    rate: rate?,
                    size: size?,
                })
            }
        }
    }

    /// Checks that `node` is one of the `[[nodes]]` and, for a flow at its EUD, has an EUD.
    fn node(&mut self, node: NodeId, at: At) {
        match (self.nodes.get(&node), at) {
            (None, _) => self.problems.push(TrafficProblem::NotANode(node)),
            (Some(c), At::Eud(kind)) if c.eud.is_none() => {
                self.problems.push(TrafficProblem::NoEud { kind, node });
            }
            (Some(_), At::Eud(_) | At::Node) => {}
        }
    }

    /// A flow from an EUD to the internet: it needs a gateway in every run.
    fn internet(&mut self, kind: TrafficKind, from: NodeId, gateways: Gateways) {
        self.node(from, At::Eud(kind));
        match gateways {
            Gateways::InEveryRun => {}
            Gateways::NotInEveryRun => self.problems.push(TrafficProblem::NoGateway(kind)),
        }
    }

    /// A flow between two EUDs; `None` from a node to itself, which is checked once.
    fn directed(&mut self, kind: TrafficKind, from: NodeId, to: NodeId) -> Option<Directed> {
        let Some(directed) = Directed::new(from, to) else {
            self.problems
                .push(TrafficProblem::ToItself { kind, node: from });
            self.node(from, At::Eud(kind));
            return None;
        };
        self.node(from, At::Eud(kind));
        self.node(to, At::Eud(kind));
        Some(directed)
    }

    /// A list of distinct nodes, at least one, each taking part `at`. A node listed again is
    /// reported once, as listed twice.
    fn set(&mut self, kind: TrafficKind, nodes: Vec<NodeId>, at: At) -> Option<NodeSet> {
        let mut set = BTreeSet::new();
        for node in nodes {
            if !set.insert(node) {
                self.problems.push(TrafficProblem::Repeated { kind, node });
                continue;
            }
            self.node(node, at);
        }
        if set.is_empty() {
            self.problems.push(TrafficProblem::NoNodes(kind));
            return None;
        }
        Some(NodeSet(set))
    }
}

#[cfg(test)]
mod tests;
