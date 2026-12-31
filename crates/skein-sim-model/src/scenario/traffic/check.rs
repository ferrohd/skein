// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The traffic check: each flow read against the `[[nodes]]` and the run's duration, its name
//! given or by default and unique.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::non_empty::{NonEmpty, both};
use thiserror::Error;

use super::{
    BulkLoad, Directed, Flow, FlowLength, FlowWindow, NodeSet, PttTiming, Reports, Sessions,
    TlsSessions, Traffic,
};
use crate::scenario::events::check::Capabilities;
use crate::scenario::raw::traffic::{Destination, RawTraffic, RawWindow};
use crate::scenario::values::{DatagramSize, FlowName, Names, TrafficKind, Transport};
use crate::units::{PositiveSeconds, Rate, Seconds};

/// Why a flow cannot run as the scenario has it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum TrafficProblem {
    /// A node that is not one of the `[[nodes]]`.
    #[error(
        "node {0} is not one of the [[nodes]]: a group's member is {{ group, member }} or \
         {{ group, drawn }}"
    )]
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
    /// A flow between two EUDs from a node to itself.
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
    #[error(transparent)]
    StartsAfterTheEnd(StartsAfterTheEnd),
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
            Self::StartsAfterTheEnd(_) => "flow-starts-after-the-end",
            Self::NameTaken(_) => "flow-name-taken",
            Self::UdpWithoutRate => "udp-without-rate",
            Self::UdpWithoutSize => "udp-without-size",
            Self::SizeWithTcp => "size-with-tcp",
        }
    }
}

/// Whether every run of the scenario has a gateway, which flows to the internet need (ADR-092).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gateways {
    /// A `[[nodes]]` entry or a group of a fixed count is one: every run has it.
    InEveryRun,
    /// None, or only in groups that take a share of the rest, which may be none.
    NotInEveryRun,
}

/// Turns raw flows into flows, checked against the scenario's nodes and its duration, `end`, each
/// raw flow with an index of the caller's (its span). A flow without a name gets its default
/// ([`FlowName`]); names are unique. Only this makes the scenario's flows, and only if every one
/// passes.
///
/// # Errors
/// Every problem, each with its flow's index: the flows' in their order, then the subscriptions'
/// to a node that is no video source.
pub(crate) fn check_traffic<I: Clone>(
    raw: Vec<(I, RawTraffic)>,
    nodes: &BTreeMap<NodeId, Capabilities>,
    gateways: Gateways,
    end: Duration,
) -> Result<Vec<Flow>, NonEmpty<(I, TrafficProblem)>> {
    let mut sources = BTreeSet::new();
    let mut names = Names::new();
    let mut flows = Vec::new();
    let mut problems = Vec::new();
    let mut subscriptions = Vec::new();
    let check = Check { nodes };
    for (position, (index, raw)) in (1..).zip(raw) {
        let RawWindow {
            name,
            start_s,
            duration_s,
        } = raw.window();
        let window = window(start_s, duration_s, end)
            .map_err(|late| NonEmpty::new(TrafficProblem::StartsAfterTheEnd(late)));
        let kind = raw.kind();
        if let RawTraffic::VideoSubscribe(subscribe) = &raw {
            subscriptions.push((index.clone(), subscribe.source));
        }
        let traffic = check.flow(raw, gateways, &mut sources);
        let name = names
            .name(name, || FlowName::default_for(kind, position))
            .map_err(|name| NonEmpty::new(TrafficProblem::NameTaken(name)));
        match both(both(window, traffic), name) {
            Ok(((window, traffic), name)) => flows.push(Flow {
                name,
                window,
                traffic,
            }),
            Err(found) => problems.extend(found.into_iter().map(|p| (index.clone(), p))),
        }
    }
    // A source may come after its subscribers in the file.
    for (index, source) in subscriptions {
        if nodes.contains_key(&source) && !sources.contains(&source) {
            problems.push((index, TrafficProblem::NotAVideoSource(source)));
        }
    }
    NonEmpty::try_from_vec(problems).map_or(Ok(flows), Err)
}

/// The window of a `[[traffic]]` table, or of an `[[assert]]` table, which is as a flow's (ADR-110,
/// ADR-127): from `start_s`, the start of the run if not given, for `duration_s`, until the end of
/// the run if not given. The run lasts `end`.
///
/// # Errors
/// [`StartsAfterTheEnd`] when it starts at `end` or after.
pub(crate) fn window(
    start_s: Option<Seconds>,
    duration_s: Option<PositiveSeconds>,
    end: Duration,
) -> Result<FlowWindow, StartsAfterTheEnd> {
    let start: Duration = start_s.unwrap_or(Seconds::ZERO).into();
    if start >= end {
        return Err(StartsAfterTheEnd { start, end });
    }
    Ok(FlowWindow::new(
        start,
        duration_s.map_or(FlowLength::UntilTheEnd, FlowLength::For),
    ))
}

/// A window that starts at or after the end of the run: none of the run is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error(
    "starts at {} s, not before the end of the run ({} s)",
    start.as_secs_f64(),
    end.as_secs_f64()
)]
pub(crate) struct StartsAfterTheEnd {
    /// When.
    start: Duration,
    /// The run's duration.
    end: Duration,
}

/// Where a flow's node takes part: on the node itself, or at its EUD, which it then needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum At {
    /// On the node (PTT, a camera).
    Node,
    /// At the node's EUD, for a flow of this kind (08 §2.1).
    Eud(TrafficKind),
}

/// The checks of a flow against the scenario's `[[nodes]]`: each gives its value or every problem
/// it found, in the order it found them.
struct Check<'a> {
    nodes: &'a BTreeMap<NodeId, Capabilities>,
}

/// A check's value, or every problem it found.
type Checked<T> = Result<T, NonEmpty<TrafficProblem>>;

impl Check<'_> {
    /// The flow.
    ///
    /// # Errors
    /// Every problem of its shape and of the nodes it names; a video source already in `sources`.
    fn flow(
        &self,
        raw: RawTraffic,
        gateways: Gateways,
        sources: &mut BTreeSet<NodeId>,
    ) -> Checked<Traffic> {
        match raw {
            RawTraffic::Ptt(p) => {
                let talkers = self.set(TrafficKind::Ptt, p.talkers, At::Node);
                let timing = PttTiming::new(p.burst_s, p.every_s)
                    .ok_or_else(|| NonEmpty::new(TrafficProblem::BurstNotShorter));
                both(talkers, timing).map(|(talkers, timing)| Traffic::Ptt {
                    talkgroup: p.talkgroup,
                    talkers,
                    timing,
                })
            }
            RawTraffic::Cot(c) => self
                .set(TrafficKind::Cot, c.from, At::Eud(TrafficKind::Cot))
                .map(|from| {
                    Traffic::Cot(Reports {
                        from,
                        every: c.every_s,
                        size: c.size_b,
                    })
                }),
            RawTraffic::Geochat(c) => self
                .set(TrafficKind::Geochat, c.from, At::Eud(TrafficKind::Geochat))
                .map(|from| {
                    Traffic::Geochat(Reports {
                        from,
                        every: c.every_s,
                        size: c.size_b,
                    })
                }),
            RawTraffic::VideoSource(v) => {
                let on = self.node(v.node, At::Node);
                let first = if sources.insert(v.node) {
                    Ok(())
                } else {
                    Err(NonEmpty::new(TrafficProblem::SecondVideoSource(v.node)))
                };
                both(on, first).map(|((), ())| Traffic::VideoSource { node: v.node })
            }
            RawTraffic::VideoSubscribe(s) => {
                // The source may be the viewer's own node (#312): the camera is not an EUD.
                let viewer = self.node(s.node, At::Eud(TrafficKind::VideoSubscribe));
                let source = self.node(s.source, At::Node);
                both(viewer, source).map(|((), ())| Traffic::VideoSubscribe {
                    node: s.node,
                    source: s.source,
                })
            }
            RawTraffic::Bulk(b) => {
                let load = Self::bulk_load(b.protocol, b.rate_mbps, b.size_b);
                let directed = self.directed(TrafficKind::Bulk, b.from, b.to);
                both(load, directed).map(|(load, directed)| Traffic::Bulk { directed, load })
            }
            RawTraffic::Internet(i) => self
                .internet(TrafficKind::Internet, i.from, gateways)
                .map(|()| Traffic::Internet { from: i.from }),
            RawTraffic::TcpTls(s) => {
                let to = match s.to {
                    Destination::Node(to) => self
                        .directed(TrafficKind::TcpTls, s.from, to)
                        .map(TlsSessions::ToNode),
                    Destination::Internet => self
                        .internet(TrafficKind::TcpTls, s.from, gateways)
                        .map(|()| TlsSessions::ToInternet { from: s.from }),
                };
                to.map(|to| {
                    Traffic::TcpTls(Sessions {
                        to,
                        every: s.every_s,
                        size: s.size_b,
                    })
                })
            }
            RawTraffic::Probe(p) => self
                .directed(TrafficKind::Probe, p.from, p.to)
                .map(Traffic::Probe),
            RawTraffic::Broadcast(b) => self
                .set(
                    TrafficKind::Broadcast,
                    b.from,
                    At::Eud(TrafficKind::Broadcast),
                )
                .map(|from| {
                    Traffic::Broadcast(Reports {
                        from,
                        every: b.every_s,
                        size: b.size_b,
                    })
                }),
        }
    }

    /// What a bulk flow sends: TCP unless `protocol` says UDP, which needs a rate and a size.
    ///
    /// # Errors
    /// A size on TCP; a UDP load without its rate, then without its size.
    fn bulk_load(
        protocol: Option<Transport>,
        rate: Option<Rate>,
        size: Option<DatagramSize>,
    ) -> Checked<BulkLoad> {
        match protocol.unwrap_or(Transport::Tcp) {
            Transport::Tcp => match size {
                Some(_) => Err(NonEmpty::new(TrafficProblem::SizeWithTcp)),
                None => Ok(BulkLoad::Tcp { cap: rate }),
            },
            Transport::Udp => both(
                rate.ok_or_else(|| NonEmpty::new(TrafficProblem::UdpWithoutRate)),
                size.ok_or_else(|| NonEmpty::new(TrafficProblem::UdpWithoutSize)),
            )
            .map(|(rate, size)| BulkLoad::Udp { rate, size }),
        }
    }

    /// Whether `node` is one of the `[[nodes]]` and, for a flow at its EUD, has an EUD.
    ///
    /// # Errors
    /// [`TrafficProblem::NotANode`], or [`TrafficProblem::NoEud`] for a flow at its EUD.
    fn node(&self, node: NodeId, at: At) -> Checked<()> {
        match (self.nodes.get(&node), at) {
            (None, _) => Err(NonEmpty::new(TrafficProblem::NotANode(node))),
            (Some(c), At::Eud(kind)) if c.eud.is_none() => {
                Err(NonEmpty::new(TrafficProblem::NoEud { kind, node }))
            }
            (Some(_), At::Eud(_) | At::Node) => Ok(()),
        }
    }

    /// A flow from an EUD to the internet: it needs a gateway in every run.
    ///
    /// # Errors
    /// Its node's problem, then [`TrafficProblem::NoGateway`].
    fn internet(&self, kind: TrafficKind, from: NodeId, gateways: Gateways) -> Checked<()> {
        let gateway = match gateways {
            Gateways::InEveryRun => Ok(()),
            Gateways::NotInEveryRun => Err(NonEmpty::new(TrafficProblem::NoGateway(kind))),
        };
        both(self.node(from, At::Eud(kind)), gateway).map(|((), ())| ())
    }

    /// A flow between two EUDs.
    ///
    /// # Errors
    /// [`TrafficProblem::ToItself`] from a node to itself, whose node is then checked once; each
    /// node's problem.
    fn directed(&self, kind: TrafficKind, from: NodeId, to: NodeId) -> Checked<Directed> {
        let Some(directed) = Directed::new(from, to) else {
            let mut problems = NonEmpty::new(TrafficProblem::ToItself { kind, node: from });
            problems.extend(self.node(from, At::Eud(kind)).err().into_iter().flatten());
            return Err(problems);
        };
        both(self.node(from, At::Eud(kind)), self.node(to, At::Eud(kind))).map(|((), ())| directed)
    }

    /// A list of distinct nodes, at least one, each taking part `at`.
    ///
    /// # Errors
    /// Each node listed again, once each time, or not taking part as `at` asks, in the list's
    /// order; then [`TrafficProblem::NoNodes`] for an empty list.
    fn set(&self, kind: TrafficKind, nodes: Vec<NodeId>, at: At) -> Checked<NodeSet> {
        let mut seen = BTreeSet::new();
        let mut set = Vec::with_capacity(nodes.len());
        let mut problems = Vec::new();
        for node in nodes {
            if !seen.insert(node) {
                problems.push(TrafficProblem::Repeated { kind, node });
                continue;
            }
            problems.extend(self.node(node, at).err().into_iter().flatten());
            set.push(node);
        }
        let listed = NonEmpty::try_from_vec(set)
            .ok()
            .ok_or_else(|| NonEmpty::new(TrafficProblem::NoNodes(kind)));
        let distinct = NonEmpty::try_from_vec(problems).map_or(Ok(()), Err);
        both(distinct, listed).map(|((), set)| NodeSet(set.into_vec()))
    }
}
