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
use thiserror::Error;

use super::events::Capabilities;
use super::values::PositiveSeconds;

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

/// Where a TLS session goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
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

impl fmt::Display for Destination {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node(node) => write!(f, "node {node}"),
            Self::Internet => f.write_str("the internet"),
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
        /// How long each burst lasts.
        burst: Duration,
        /// How often a burst starts; longer than a burst.
        every: Duration,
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
    Bulk {
        /// The sender.
        from: NodeId,
        /// The receiver.
        to: NodeId,
    },
    /// An EUD's internet traffic through a gateway.
    Internet {
        /// The sender.
        from: NodeId,
    },
    /// TCP + TLS sessions (T25).
    TcpTls {
        /// The client.
        from: NodeId,
        /// The server.
        to: Destination,
    },
}

impl Traffic {
    /// The traffic kind's name in a scenario file.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Ptt { .. } => "ptt",
            Self::Cot { .. } => "cot",
            Self::Geochat { .. } => "geochat",
            Self::VideoSource { .. } => "video_source",
            Self::VideoSubscribe { .. } => "video_subscribe",
            Self::Bulk { .. } => "bulk",
            Self::Internet { .. } => "internet",
            Self::TcpTls { .. } => "tcp_tls",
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
                burst,
                every,
            } => write!(
                f,
                "{kind} on {talkgroup}: talkers {talkers}, {} s every {} s",
                burst.as_secs_f64(),
                every.as_secs_f64()
            ),
            Self::Cot { from } | Self::Geochat { from } => write!(f, "{kind} from {from}"),
            Self::VideoSource { node } => write!(f, "{kind} on node {node}"),
            Self::VideoSubscribe { node, source } => {
                write!(f, "{kind}: node {node} watches node {source}")
            }
            Self::Bulk { from, to } => write!(f, "{kind} from node {from} to node {to}"),
            Self::Internet { from } => write!(f, "{kind} from node {from}"),
            Self::TcpTls { from, to } => write!(f, "{kind} from node {from} to {to}"),
        }
    }
}

/// A `[[traffic]]` table as serde reads it: the kind, then the fields of that kind.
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
    NoNodes(&'static str),
    /// A node twice in one list.
    #[error("{kind}: node {node} is listed twice")]
    Repeated {
        /// The traffic kind.
        kind: &'static str,
        /// The node.
        node: NodeId,
    },
    /// A flow from a node to itself.
    #[error("{kind}: from node {node} to itself")]
    ToItself {
        /// The traffic kind.
        kind: &'static str,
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
        kind: &'static str,
        /// The node.
        node: NodeId,
    },
    /// Internet traffic in a scenario without a gateway.
    #[error("{0}: the scenario has no gateway (gateway.uplink_enabled = true)")]
    NoGateway(&'static str),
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

/// Turns raw flows into flows, checked against the scenario's nodes. Each flow comes with an
/// index of the caller's (its span); every problem is returned with its flow's index.
pub(super) fn check_traffic<I: Clone>(
    raw: Vec<(I, RawTraffic)>,
    nodes: &BTreeMap<NodeId, Capabilities>,
) -> (Vec<Traffic>, Vec<(I, TrafficProblem)>) {
    let gateway = nodes.values().any(|c| c.gateway);
    let mut sources = BTreeSet::new();
    let mut flows = Vec::new();
    let mut problems = Vec::new();
    let mut subscriptions = Vec::new();
    for (index, raw) in raw {
        let mut check = Check {
            nodes,
            problems: Vec::new(),
        };
        let flow = check.flow(raw, gateway, &mut sources);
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
        gateway: bool,
        sources: &mut BTreeSet<NodeId>,
    ) -> Option<Traffic> {
        let flow = match raw {
            RawTraffic::Ptt(p) => {
                let talkers = self.set("ptt", p.talkers, false)?;
                let (burst, every) = (Duration::from(p.burst_s), Duration::from(p.every_s));
                if burst >= every {
                    self.problems.push(TrafficProblem::BurstNotShorter);
                }
                Traffic::Ptt {
                    talkgroup: p.talkgroup,
                    talkers,
                    burst,
                    every,
                }
            }
            RawTraffic::Cot(c) => Traffic::Cot {
                from: self.set("cot", c.from, true)?,
            },
            RawTraffic::Geochat(c) => Traffic::Geochat {
                from: self.set("geochat", c.from, true)?,
            },
            RawTraffic::VideoSource(v) => {
                self.node(v.node, None);
                if !sources.insert(v.node) {
                    self.problems
                        .push(TrafficProblem::SecondVideoSource(v.node));
                }
                Traffic::VideoSource { node: v.node }
            }
            RawTraffic::VideoSubscribe(s) => {
                self.node(s.node, Some("video_subscribe"));
                self.node(s.source, None);
                Traffic::VideoSubscribe {
                    node: s.node,
                    source: s.source,
                }
            }
            RawTraffic::Bulk(b) => {
                self.pair("bulk", b.from, b.to);
                Traffic::Bulk {
                    from: b.from,
                    to: b.to,
                }
            }
            RawTraffic::Internet(i) => {
                self.node(i.from, Some("internet"));
                if !gateway {
                    self.problems.push(TrafficProblem::NoGateway("internet"));
                }
                Traffic::Internet { from: i.from }
            }
            RawTraffic::TcpTls(s) => {
                match s.to {
                    Destination::Node(to) => self.pair("tcp_tls", s.from, to),
                    Destination::Internet => {
                        self.node(s.from, Some("tcp_tls"));
                        if !gateway {
                            self.problems.push(TrafficProblem::NoGateway("tcp_tls"));
                        }
                    }
                }
                Traffic::TcpTls {
                    from: s.from,
                    to: s.to,
                }
            }
        };
        Some(flow)
    }

    /// Checks that `node` is one of the `[[nodes]]` and, for a flow at its EUD (`eud_kind`), has
    /// an EUD.
    fn node(&mut self, node: NodeId, eud_kind: Option<&'static str>) {
        match (self.nodes.get(&node), eud_kind) {
            (None, _) => self.problems.push(TrafficProblem::NotANode(node)),
            (Some(c), Some(kind)) if c.eud.is_none() => {
                self.problems.push(TrafficProblem::NoEud { kind, node });
            }
            (Some(_), _) => {}
        }
    }

    /// Checks a flow between two EUDs.
    fn pair(&mut self, kind: &'static str, from: NodeId, to: NodeId) {
        if from == to {
            self.problems
                .push(TrafficProblem::ToItself { kind, node: from });
        }
        self.node(from, Some(kind));
        self.node(to, Some(kind));
    }

    /// A list of distinct nodes, at least one, each at its EUD if `at_eud`.
    fn set(&mut self, kind: &'static str, nodes: Vec<NodeId>, at_eud: bool) -> Option<NodeSet> {
        let mut set = BTreeSet::new();
        for node in nodes {
            if !set.insert(node) {
                self.problems.push(TrafficProblem::Repeated { kind, node });
            }
            self.node(node, at_eud.then_some(kind));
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
