// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A `[[traffic]]` table as serde reads it; the traffic check turns it into a flow.

use std::fmt;

use serde::Deserialize;
use serde::de::{self, Deserializer, Unexpected, Visitor};
use skein_common::identity::NodeId;

use crate::scenario::values::{
    DatagramSize, FlowName, ResponseSize, Talkgroup, TrafficKind, Transport,
};
use crate::units::{PositiveSeconds, Rate, Seconds};

/// A `[[traffic]]` table as serde reads it: the kind, then the fields of that kind. The names are
/// [`TrafficKind`]'s text forms (a test reads every kind). Every kind also takes `name`,
/// `start_s` and `duration_s` (ADR-110); each table has them, as each event has its `at_s`, since
/// serde's `flatten` would let unknown keys through.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum RawTraffic {
    Ptt(RawPtt),
    Cot(RawReports),
    Geochat(RawReports),
    VideoSource(OnNode),
    VideoSubscribe(Subscribe),
    Bulk(RawBulk),
    Internet(FromOne),
    TcpTls(Session),
    Probe(Between),
}

/// The fields every `[[traffic]]` table may have: a flow's name and window.
#[derive(Debug, Clone)]
pub(crate) struct RawWindow {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
}

impl RawTraffic {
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
pub(crate) struct RawPtt {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) talkgroup: Talkgroup,
    pub(crate) talkers: Vec<NodeId>,
    pub(crate) burst_s: PositiveSeconds,
    pub(crate) every_s: PositiveSeconds,
}

/// A `cot` or `geochat` table: its senders, how often each sends and how much (ADR-121). Both
/// are required: the plan sets no rate or size for an EUD's SA or chat.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawReports {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) from: Vec<NodeId>,
    pub(crate) every_s: PositiveSeconds,
    pub(crate) size_b: DatagramSize,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FromOne {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) from: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OnNode {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) node: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Subscribe {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) node: NodeId,
    pub(crate) source: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Between {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) from: NodeId,
    pub(crate) to: NodeId,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawBulk {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) from: NodeId,
    pub(crate) to: NodeId,
    pub(crate) protocol: Option<Transport>,
    pub(crate) rate_mbps: Option<Rate>,
    pub(crate) size_b: Option<DatagramSize>,
}

/// A `tcp_tls` table: its client, its server, how often a session starts and what each response
/// holds (ADR-126). Both are required: the plan sets neither.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Session {
    pub(crate) name: Option<FlowName>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
    pub(crate) from: NodeId,
    pub(crate) to: Destination,
    pub(crate) every_s: PositiveSeconds,
    pub(crate) size_b: ResponseSize,
}

/// Where a TLS session goes, as a scenario writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Destination {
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
