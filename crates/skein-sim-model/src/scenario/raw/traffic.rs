// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A `[[traffic]]` table as serde reads it; the traffic check turns it into a flow. A scenario reads
//! its targets as written (`NodeRef`, and `SenderRef` in a list of senders), and each run resolves
//! them into node IDs ([`RawTraffic::resolve`]), which the check reads.

use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, MapAccess, Unexpected, Visitor};
use skein_common::identity::NodeId;
use skein_common::radio::groups::Talkgroup;

use crate::scenario::targets::{NodeRef, Resolve, SenderRef, TargetProblem, member_of_table};
use crate::scenario::values::{
    DatagramSize, FlowName, IntOr, IntOrKeyword, ResponseSize, TrafficKind, Transport,
};
use crate::units::{PositiveSeconds, Rate, Seconds};

/// A `[[traffic]]` table as serde reads it: the kind, then the fields of that kind. The names are
/// [`TrafficKind`]'s text forms (a test reads every kind). Every kind also takes `name`,
/// `start_s` and `duration_s` (ADR-110); each table has them, as each event has its `at_s`, since
/// serde's `flatten` would let unknown keys through. `N` is how it names a node, and `S` a list's
/// sender: as written, or resolved into IDs.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    bound(deserialize = "N: Deserialize<'de>, S: Deserialize<'de>, \
                         Destination<N>: Deserialize<'de>")
)]
pub(crate) enum RawTraffic<N = NodeId, S = NodeId> {
    Ptt(RawPtt<S>),
    Cot(RawReports<S>),
    Geochat(RawReports<S>),
    VideoSource(OnNode<N>),
    VideoSubscribe(Subscribe<N>),
    Bulk(RawBulk<N>),
    Internet(FromOne<N>),
    TcpTls(Session<N>),
    Probe(Between<N>),
    Broadcast(RawReports<S>),
}

/// The fields every `[[traffic]]` table may have: a flow's name and window.
#[derive(Debug, Clone)]
pub(crate) struct RawWindow {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
}

impl<N, S> RawTraffic<N, S> {
    /// The table's kind.
    pub(crate) const fn kind(&self) -> TrafficKind {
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
            Self::Broadcast(_) => TrafficKind::Broadcast,
        }
    }

    /// The table's name and window fields.
    pub(crate) fn window(&self) -> RawWindow {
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
            Self::Cot(t) | Self::Geochat(t) | Self::Broadcast(t) => of!(t),
            Self::VideoSource(t) => of!(t),
            Self::VideoSubscribe(t) => of!(t),
            Self::Bulk(t) => of!(t),
            Self::Internet(t) => of!(t),
            Self::TcpTls(t) => of!(t),
            Self::Probe(t) => of!(t),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawPtt<S = NodeId> {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) talkgroup: Talkgroup,
    pub(crate) talkers: Vec<S>,
    pub(crate) burst_s: PositiveSeconds,
    pub(crate) every_s: PositiveSeconds,
}

/// A `cot`, `geochat` or `broadcast` table: its senders, how often each sends and how much
/// (ADR-121, ADR-140). Both are required: the plan sets no rate or size for an EUD's SA, chat or
/// broadcasts.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawReports<S = NodeId> {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) from: Vec<S>,
    pub(crate) every_s: PositiveSeconds,
    pub(crate) size_b: DatagramSize,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FromOne<N = NodeId> {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) from: N,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OnNode<N = NodeId> {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) node: N,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Subscribe<N = NodeId> {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) node: N,
    pub(crate) source: N,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Between<N = NodeId> {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) from: N,
    pub(crate) to: N,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawBulk<N = NodeId> {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) from: N,
    pub(crate) to: N,
    pub(crate) protocol: Option<Transport>,
    pub(crate) rate_mbps: Option<Rate>,
    pub(crate) size_b: Option<DatagramSize>,
}

/// A `tcp_tls` table: its client, its server, how often a session starts and what each response
/// holds (ADR-126). Both are required: the plan sets neither.
#[derive(Debug, Clone, Deserialize)]
#[serde(
    deny_unknown_fields,
    bound(deserialize = "N: Deserialize<'de>, Destination<N>: Deserialize<'de>")
)]
pub(crate) struct Session<N = NodeId> {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) from: N,
    pub(crate) to: Destination<N>,
    pub(crate) every_s: PositiveSeconds,
    pub(crate) size_b: ResponseSize,
}

/// Where a TLS session goes, as a scenario writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Destination<N = NodeId> {
    /// A node's EUD.
    Node(N),
    /// The TLS test server of the "internet" namespace (08 §2.1), through a gateway.
    Internet,
}

impl IntOrKeyword for Destination {
    const KEYWORD: &'static str = "internet";
    const OF_KEYWORD: Self = Self::Internet;

    fn of_integer(n: i64) -> Option<Self> {
        NodeId::try_from(n).ok().map(Self::Node)
    }

    fn integers(f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a node ID")
    }
}

impl<'de> Deserialize<'de> for Destination {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(IntOr::new())
    }
}

/// The serde visitor of a [`Destination`] as a scenario writes it: a node ID, a group's member as a
/// table, or the keyword.
struct TargetOrInternet;

impl<'de> Visitor<'de> for TargetOrInternet {
    type Value = Destination<NodeRef>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a node ID, a group's member as {{ group, member }} or {{ group, drawn }}, or \"{}\"",
            Destination::KEYWORD
        )
    }

    fn visit_i64<E: de::Error>(self, n: i64) -> Result<Self::Value, E> {
        NodeId::try_from(n)
            .ok()
            .map(|node| Destination::Node(NodeRef::Node(node)))
            .ok_or_else(|| E::invalid_value(Unexpected::Signed(n), &self))
    }

    fn visit_u64<E: de::Error>(self, n: u64) -> Result<Self::Value, E> {
        match i64::try_from(n) {
            Ok(n) => self.visit_i64(n),
            Err(_) => Err(E::invalid_value(Unexpected::Unsigned(n), &self)),
        }
    }

    fn visit_str<E: de::Error>(self, s: &str) -> Result<Self::Value, E> {
        if s == Destination::KEYWORD {
            Ok(Destination::Internet)
        } else {
            Err(E::invalid_value(Unexpected::Str(s), &self))
        }
    }

    fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        member_of_table(map).map(Destination::Node)
    }
}

impl<'de> Deserialize<'de> for Destination<NodeRef> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(TargetOrInternet)
    }
}

impl RawTraffic<NodeRef, SenderRef> {
    /// The table with its targets resolved in a run.
    ///
    /// # Errors
    /// [`TargetProblem`] for the first target that names no node of the run.
    pub(crate) fn resolve(&self, run: &mut impl Resolve) -> Result<RawTraffic, TargetProblem> {
        Ok(match self {
            Self::Ptt(p) => RawTraffic::Ptt(RawPtt {
                name: p.name.clone(),
                start_s: p.start_s,
                duration_s: p.duration_s,
                talkgroup: p.talkgroup,
                talkers: run.senders(&p.talkers)?,
                burst_s: p.burst_s,
                every_s: p.every_s,
            }),
            Self::Cot(r) => RawTraffic::Cot(r.resolve(run)?),
            Self::Geochat(r) => RawTraffic::Geochat(r.resolve(run)?),
            Self::Broadcast(r) => RawTraffic::Broadcast(r.resolve(run)?),
            Self::VideoSource(v) => RawTraffic::VideoSource(OnNode {
                name: v.name.clone(),
                start_s: v.start_s,
                duration_s: v.duration_s,
                node: run.node(&v.node)?,
            }),
            Self::VideoSubscribe(v) => RawTraffic::VideoSubscribe(Subscribe {
                name: v.name.clone(),
                start_s: v.start_s,
                duration_s: v.duration_s,
                node: run.node(&v.node)?,
                source: run.node(&v.source)?,
            }),
            Self::Bulk(b) => RawTraffic::Bulk(RawBulk {
                name: b.name.clone(),
                start_s: b.start_s,
                duration_s: b.duration_s,
                from: run.node(&b.from)?,
                to: run.node(&b.to)?,
                protocol: b.protocol,
                rate_mbps: b.rate_mbps,
                size_b: b.size_b,
            }),
            Self::Internet(i) => RawTraffic::Internet(FromOne {
                name: i.name.clone(),
                start_s: i.start_s,
                duration_s: i.duration_s,
                from: run.node(&i.from)?,
            }),
            Self::TcpTls(t) => RawTraffic::TcpTls(Session {
                name: t.name.clone(),
                start_s: t.start_s,
                duration_s: t.duration_s,
                from: run.node(&t.from)?,
                to: match &t.to {
                    Destination::Node(to) => Destination::Node(run.node(to)?),
                    Destination::Internet => Destination::Internet,
                },
                every_s: t.every_s,
                size_b: t.size_b,
            }),
            Self::Probe(p) => RawTraffic::Probe(Between {
                name: p.name.clone(),
                start_s: p.start_s,
                duration_s: p.duration_s,
                from: run.node(&p.from)?,
                to: run.node(&p.to)?,
            }),
        })
    }
}

impl RawReports<SenderRef> {
    /// The table with its senders resolved.
    fn resolve(&self, run: &mut impl Resolve) -> Result<RawReports, TargetProblem> {
        Ok(RawReports {
            name: self.name.clone(),
            start_s: self.start_s,
            duration_s: self.duration_s,
            from: run.senders(&self.from)?,
            every_s: self.every_s,
            size_b: self.size_b,
        })
    }
}
