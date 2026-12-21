// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Traffic (08 §2.4, ADR-092): which flows run, between which nodes. Rates, sizes and timing arrive
//! with the generators (S2.10). Flows that start on an end-user device run in its namespace
//! (08 §2.1), so their nodes need an `eud`.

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
use super::values::PositiveSeconds;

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
pub enum TrafficKind {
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
}

impl TextForm for TrafficKind {
    const WHAT: &'static str = "traffic kind";
}

/// Lowest talkgroup (04 §9: talkgroup n → RTP 239.73.16.n).
const TALKGROUP_MIN: u8 = 1;
/// Highest talkgroup (04 §9, 07 §7.1: 16 talkgroups).
const TALKGROUP_MAX: u8 = 16;

/// A PTT talkgroup, 1–16 (04 §9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct Talkgroup(u8);

/// A talkgroup outside 1–16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a talkgroup is {TALKGROUP_MIN}–{TALKGROUP_MAX}, got {0}")]
pub struct TalkgroupError(i64);

impl Talkgroup {
    /// The talkgroup's number.
    #[must_use]
    pub const fn get(self) -> u8 {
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
pub struct NodeSet(BTreeSet<NodeId>);

impl NodeSet {
    /// The nodes, in ID order.
    pub fn iter(&self) -> impl Iterator<Item = NodeId> + '_ {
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
pub struct PttTiming {
    burst: PositiveSeconds,
    every: PositiveSeconds,
}

impl PttTiming {
    /// Bursts of `burst` every `every`; `None` unless the burst is the shorter.
    #[must_use]
    pub fn new(burst: PositiveSeconds, every: PositiveSeconds) -> Option<Self> {
        (burst < every).then_some(Self { burst, every })
    }

    /// How long each burst lasts.
    #[must_use]
    pub const fn burst(self) -> Duration {
        self.burst.get()
    }

    /// How often a burst starts.
    #[must_use]
    pub const fn every(self) -> Duration {
        self.every.get()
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
    pub fn new(from: NodeId, to: NodeId) -> Option<Self> {
        (from != to).then_some(Self { from, to })
    }

    /// The sending end.
    #[must_use]
    pub const fn from_node(self) -> NodeId {
        self.from
    }

    /// The receiving end.
    #[must_use]
    pub const fn to_node(self) -> NodeId {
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

/// A flow of a run. Rates, sizes and timing arrive with S2.10.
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
    /// Bulk data from one EUD to another (CS1, capped).
    Bulk(Directed),
    /// An EUD's internet traffic through a gateway.
    Internet {
        /// The sender.
        from: NodeId,
    },
    /// TCP + TLS sessions (T25).
    TcpTls(TlsSessions),
}

impl Traffic {
    /// The flow's kind.
    #[must_use]
    pub const fn kind(&self) -> TrafficKind {
        match self {
            Self::Ptt { .. } => TrafficKind::Ptt,
            Self::Cot { .. } => TrafficKind::Cot,
            Self::Geochat { .. } => TrafficKind::Geochat,
            Self::VideoSource { .. } => TrafficKind::VideoSource,
            Self::VideoSubscribe { .. } => TrafficKind::VideoSubscribe,
            Self::Bulk(_) => TrafficKind::Bulk,
            Self::Internet { .. } => TrafficKind::Internet,
            Self::TcpTls(_) => TrafficKind::TcpTls,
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
            Self::Bulk(directed) => write!(f, "{kind} {directed}"),
            Self::Internet { from } => write!(f, "{kind} from node {from}"),
            Self::TcpTls(sessions) => write!(f, "{kind} {sessions}"),
        }
    }
}

/// A `[[traffic]]` table as serde reads it: the kind, then the fields of that kind. The names are
/// [`TrafficKind`]'s text forms (a test reads every kind).
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum RawTraffic {
    Ptt(RawPtt),
    Cot(FromMany),
    Geochat(FromMany),
    VideoSource(OnNode),
    VideoSubscribe(Subscribe),
    Bulk(Between),
    Internet(FromOne),
    TcpTls(Session),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawPtt {
    talkgroup: Talkgroup,
    talkers: Vec<NodeId>,
    burst_s: PositiveSeconds,
    every_s: PositiveSeconds,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FromMany {
    from: Vec<NodeId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FromOne {
    from: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OnNode {
    node: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Subscribe {
    node: NodeId,
    source: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Between {
    from: NodeId,
    to: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Session {
    from: NodeId,
    to: Destination,
}

/// Why a flow cannot run as the scenario has it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TrafficProblem {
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
}

impl TrafficProblem {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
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

/// Turns raw flows into flows, checked against the scenario's nodes. Each flow comes with an
/// index of the caller's (its span); every problem is returned with its flow's index.
pub(super) fn check_traffic<I: Clone>(
    raw: Vec<(I, RawTraffic)>,
    nodes: &BTreeMap<NodeId, Capabilities>,
    gateways: Gateways,
) -> (Vec<Traffic>, Vec<(I, TrafficProblem)>) {
    let mut sources = BTreeSet::new();
    let mut flows = Vec::new();
    let mut problems = Vec::new();
    let mut subscriptions = Vec::new();
    for (index, raw) in raw {
        let mut check = Check {
            nodes,
            problems: Vec::new(),
        };
        let flow = check.flow(raw, gateways, &mut sources);
        if let Some(Traffic::VideoSubscribe { source, .. }) = &flow {
            subscriptions.push((index.clone(), *source));
        }
        problems.extend(check.problems.into_iter().map(|p| (index.clone(), p)));
        flows.extend(flow);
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
            RawTraffic::Bulk(b) => Traffic::Bulk(self.directed(TrafficKind::Bulk, b.from, b.to)?),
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
        };
        Some(flow)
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
