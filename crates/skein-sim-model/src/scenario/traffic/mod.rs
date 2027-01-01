// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Traffic (08 §2.4, ADR-092, ADR-110): which flows run, between which nodes, under which name and
//! when. Flows that start on an end-user device run in its namespace (08 §2.1), so their nodes
//! need an `eud`. The generators (S2.10) add each kind's rates, sizes and timing: `probe` and
//! `bulk` have theirs; `ptt` its bursts; `cot`, `geochat` and `broadcast` the period and size each
//! scenario gives them (ADR-121, ADR-140); `tcp_tls` the period of its sessions and the size of
//! their responses (ADR-126).

use std::fmt;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::non_empty::NonEmpty;
use skein_common::radio::groups::Talkgroup;

use super::values::{DatagramSize, FlowName, PROBE_SIZE, ResponseSize, TrafficKind};
use crate::units::{PositiveSeconds, Rate};

pub(super) mod check;
pub(super) mod draws;

/// How often a probe sends: 50 packets a second (T3, 08 §3), one every 20 ms.
pub const PROBE_INTERVAL: Duration = Duration::from_millis(20);

/// When a flow runs (ADR-110): from `start`, for a time or until the end of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlowWindow {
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
    pub const fn start(self) -> Duration {
        self.start
    }

    /// When it ends in a run of `duration`: after its length, or with the run.
    #[must_use]
    pub fn end(self, duration: Duration) -> Duration {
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
    pub const fn name(&self) -> &FlowName {
        &self.name
    }

    /// When it runs.
    #[must_use]
    pub const fn window(&self) -> FlowWindow {
        self.window
    }

    /// What runs.
    #[must_use]
    pub const fn traffic(&self) -> &Traffic {
        &self.traffic
    }
}

impl fmt::Display for Flow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}{}", self.name, self.traffic, self.window)
    }
}

/// What a bulk flow sends (ADR-110).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BulkLoad {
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

/// Distinct nodes, at least one, in the scenario's order: a PTT flow's talkers take their turns in
/// it (ADR-121).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSet(NonEmpty<NodeId>);

impl NodeSet {
    /// The nodes, in the scenario's order.
    #[must_use]
    pub const fn nodes(&self) -> &NonEmpty<NodeId> {
        &self.0
    }

    /// The nodes, in the scenario's order, one by one.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = NodeId> + '_ {
        self.0.iter().copied()
    }
}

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

/// What each EUD of a `cot`, `geochat` or `broadcast` flow sends (ADR-121, ADR-140): a datagram of
/// `size` every `every`. The scenario sets both, since the plan sets no rate or size for an EUD's
/// SA, chat or broadcasts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reports {
    /// The senders.
    pub(crate) from: NodeSet,
    /// How often each sends.
    pub(crate) every: PositiveSeconds,
    /// Each datagram's payload.
    pub(crate) size: DatagramSize,
}

impl Reports {
    /// The senders.
    #[must_use]
    pub const fn from(&self) -> &NodeSet {
        &self.from
    }

    /// How often each sends.
    #[must_use]
    pub const fn every(&self) -> PositiveSeconds {
        self.every
    }

    /// Each datagram's payload.
    #[must_use]
    pub const fn size(&self) -> DatagramSize {
        self.size
    }
}

impl fmt::Display for Reports {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "from {}, {} every {} s",
            self.from,
            self.size,
            self.every.get().as_secs_f64()
        )
    }
}

/// How a PTT flow talks: bursts of `burst`, one starting every `every`, which is longer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PttTiming {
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
    pub const fn burst(self) -> PositiveSeconds {
        self.burst
    }

    /// How often a burst starts.
    #[must_use]
    pub const fn every(self) -> PositiveSeconds {
        self.every
    }
}

/// A flow from one node's EUD to another's: two different nodes, in this direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Directed {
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
    pub const fn sender(self) -> NodeId {
        self.from
    }

    /// The receiving end.
    #[must_use]
    pub const fn receiver(self) -> NodeId {
        self.to
    }
}

impl fmt::Display for Directed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "from node {} to node {}", self.from, self.to)
    }
}

/// Where TCP + TLS sessions go (T25): to another node's EUD, or to the internet through a gateway.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsSessions {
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

/// A `tcp_tls` flow's sessions (ADR-126): where they go, one starting every `every`, each answered
/// with `size`. The scenario sets both, since the plan sets neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sessions {
    /// Where they go.
    pub(crate) to: TlsSessions,
    /// How often one starts: also how long each may take.
    pub(crate) every: PositiveSeconds,
    /// Each response's bytes.
    pub(crate) size: ResponseSize,
}

impl Sessions {
    /// Where they go.
    #[must_use]
    pub const fn to(self) -> TlsSessions {
        self.to
    }

    /// How often one starts: also how long each may take.
    #[must_use]
    pub const fn every(self) -> PositiveSeconds {
        self.every
    }

    /// Each response's bytes.
    #[must_use]
    pub const fn size(self) -> ResponseSize {
        self.size
    }
}

impl fmt::Display for Sessions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}, a session every {} s, each answered with {}",
            self.to,
            self.every.get().as_secs_f64(),
            self.size
        )
    }
}

/// What a flow sends, between which nodes. Each kind's rates, sizes and timing arrive with its
/// generator (S2.10a: `probe`, `bulk`; S2.10b: `cot`, `geochat`, `ptt`; S2.10c: `tcp_tls`;
/// S2.27: `broadcast`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Traffic {
    /// Voice bursts on a talkgroup, the talkers taking turns (pttd's `POST /ptt` test hook, 07 §7).
    Ptt {
        /// The talkgroup.
        talkgroup: Talkgroup,
        /// Who talks.
        talkers: NodeSet,
        /// How long and how often.
        timing: PttTiming,
    },
    /// CoT situational awareness from these nodes' EUDs, to ATAK's SA group (04 §9).
    Cot(Reports),
    /// `GeoChat` messages from these nodes' EUDs, to ATAK's chat group (04 §9).
    Geochat(Reports),
    /// The node's camera (videod; `videotestsrc` in the simulator).
    VideoSource {
        /// The node.
        node: NodeId,
    },
    /// A node's EUD opens `rtsp://10.73.255.254:8554/skein-<source>` (07 §7.2).
    VideoSubscribe {
        /// The viewer.
        node: NodeId,
        /// The node whose camera it watches: another node's, or the viewer's own (#312), whose
        /// stream then stays on the node. Not a [`Directed`] pair, which joins two nodes.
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
    TcpTls(Sessions),
    /// [`PROBE_SIZE`] datagrams every [`PROBE_INTERVAL`] from one EUD to another, whose gaps show
    /// a reroute (T3).
    Probe(Directed),
    /// Datagrams from these nodes' EUDs to the mesh subnet's broadcast address, 10.73.255.255
    /// (04 §9), which batman-adv floods (ADR-140).
    Broadcast(Reports),
}

impl Traffic {
    /// The flow's kind.
    #[must_use]
    pub const fn kind(&self) -> TrafficKind {
        match self {
            Self::Ptt { .. } => TrafficKind::Ptt,
            Self::Cot(_) => TrafficKind::Cot,
            Self::Geochat(_) => TrafficKind::Geochat,
            Self::VideoSource { .. } => TrafficKind::VideoSource,
            Self::VideoSubscribe { .. } => TrafficKind::VideoSubscribe,
            Self::Bulk { .. } => TrafficKind::Bulk,
            Self::Internet { .. } => TrafficKind::Internet,
            Self::TcpTls(_) => TrafficKind::TcpTls,
            Self::Probe(_) => TrafficKind::Probe,
            Self::Broadcast(_) => TrafficKind::Broadcast,
        }
    }

    /// What its file holds, if the testbed generates it yet: datagrams, a stream's seconds or
    /// sessions (ADR-110). The others are placeholders without a file.
    #[must_use]
    pub const fn measure(&self) -> Option<Measure> {
        match self {
            Self::Probe(_)
            | Self::Bulk {
                load: BulkLoad::Udp { .. },
                ..
            }
            | Self::Cot(_)
            | Self::Geochat(_)
            | Self::Broadcast(_)
            | Self::Ptt { .. } => Some(Measure::Datagrams),
            Self::Bulk {
                load: BulkLoad::Tcp { .. },
                ..
            } => Some(Measure::Stream),
            Self::TcpTls(Sessions {
                to: TlsSessions::ToNode(_),
                ..
            }) => Some(Measure::Sessions),
            Self::TcpTls(Sessions {
                to: TlsSessions::ToInternet { .. },
                ..
            })
            | Self::Internet { .. }
            | Self::VideoSource { .. }
            | Self::VideoSubscribe { .. } => None,
        }
    }
}

/// What a flow's file holds (ADR-110).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measure {
    /// A row per datagram sent and per receiver that got it.
    Datagrams,
    /// A stream's connections and the bytes of each second.
    Stream,
    /// A row per TLS session.
    Sessions,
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
                timing.burst().get().as_secs_f64(),
                timing.every().get().as_secs_f64()
            ),
            Self::Cot(reports) | Self::Geochat(reports) | Self::Broadcast(reports) => {
                write!(f, "{kind} {reports}")
            }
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

#[cfg(test)]
mod tests;
