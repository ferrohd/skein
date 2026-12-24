// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The asserts' check (ADR-127): each `[[assert]]` table read against the scenario's flows, its
//! `[[nodes]]` and its duration, its name given or by default and unique.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::{
    Aggregation, AirtimeMeasure, Assert, AssertName, DatagramMeasure, Metric, MetricKind, Pairs,
    SessionMeasure,
};
use crate::scenario::raw::asserts::RawAssert;
use crate::scenario::traffic::{Flow, FlowLength, FlowWindow, Measure};
use crate::scenario::values::FlowName;
use crate::units::Seconds;

/// Why an assert cannot be judged as the scenario has it.
#[derive(Debug, Clone, PartialEq, Error)]
pub(crate) enum AssertProblem {
    /// A node that is not one of the `[[nodes]]`.
    #[error("node {0} is not one of the [[nodes]]: asserts name nodes with a fixed ID")]
    NotANode(NodeId),
    /// A flow the scenario does not have.
    #[error("{metric}: the scenario has no flow {flow}")]
    NotAFlow {
        /// The metric.
        metric: MetricKind,
        /// The flow.
        flow: FlowName,
    },
    /// A flow metric without its flow.
    #[error("{0} needs flow, the flow it measures")]
    NoFlow(MetricKind),
    /// A flow of a kind the metric does not measure.
    #[error("{metric}: flow {flow} {}", match measure {
        Some(Measure::Datagrams) => "sends datagrams",
        Some(Measure::Stream) => "is a stream",
        Some(Measure::Sessions) => "runs sessions",
        None => "is not measured yet",
    })]
    WrongFlow {
        /// The metric.
        metric: MetricKind,
        /// The flow.
        flow: FlowName,
        /// What the flow's file holds, if it has one.
        measure: Option<Measure>,
    },
    /// A selector the metric does not take.
    #[error("{metric} takes no {selector}")]
    NotTaken {
        /// The metric.
        metric: MetricKind,
        /// The selector.
        selector: Selector,
    },
    /// `reroute_s` without the events it follows.
    #[error("reroute_s needs event, the kind of event it follows")]
    NoEvent,
    /// No thresholds.
    #[error("{0}: the list of thresholds is empty")]
    NoThresholds(MetricKind),
    /// An aggregation that does not apply to the metric's samples.
    #[error("{metric}: {aggregation} does not apply to its samples, which are {}", match metric.nature() {
        super::Nature::Trend => "numbers (avg, min, max, med, p(N), count)",
        super::Nature::Rate => "yes or no (rate, count)",
    })]
    NotForSamples {
        /// The metric.
        metric: MetricKind,
        /// The aggregation.
        aggregation: Aggregation,
    },
    /// A window that starts at or after the end of the run.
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
    /// An assert name that an earlier assert has, given or by default.
    #[error("assert name {0} is taken by an earlier assert")]
    NameTaken(AssertName),
}

impl AssertProblem {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NotANode(_) => "not-a-node",
            Self::NotAFlow { .. } => "not-a-flow",
            Self::NoFlow(_) => "no-flow",
            Self::WrongFlow { .. } => "wrong-flow",
            Self::NotTaken { .. } => "selector-not-taken",
            Self::NoEvent => "no-event",
            Self::NoThresholds(_) => "no-thresholds",
            Self::NotForSamples { .. } => "aggregation-not-for-samples",
            Self::StartsAfterTheEnd { .. } => "assert-starts-after-the-end",
            Self::NameTaken(_) => "assert-name-taken",
        }
    }
}

/// What an assert table may select besides its flow. The text form is its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(crate) enum Selector {
    /// `flow`.
    #[strum(to_string = "flow")]
    Flow,
    /// `sender`.
    #[strum(to_string = "sender")]
    Sender,
    /// `receiver`.
    #[strum(to_string = "receiver")]
    Receiver,
    /// `event`.
    #[strum(to_string = "event")]
    Event,
    /// `band`.
    #[strum(to_string = "band")]
    Band,
}

impl TextForm for Selector {
    const WHAT: &'static str = "assert selector";
}

/// Turns raw asserts into asserts, checked against the scenario's `flows`, its `[[nodes]]` and
/// its duration, `end`, each raw assert with an index of the caller's (its span). An assert
/// without a name gets its default ([`AssertName`]); names are unique.
///
/// # Errors
/// Every problem, each with its assert's index, in the asserts' order.
pub(crate) fn check_asserts<I: Clone>(
    raw: Vec<(I, RawAssert)>,
    flows: &[Flow],
    nodes: &BTreeSet<NodeId>,
    end: Duration,
) -> Result<Vec<Assert>, NonEmpty<(I, AssertProblem)>> {
    let flows: BTreeMap<&FlowName, Option<Measure>> = flows
        .iter()
        .map(|flow| (flow.name(), flow.traffic().measure()))
        .collect();
    let mut names = BTreeSet::new();
    let mut asserts = Vec::new();
    let mut problems = Vec::new();
    for (position, (index, raw)) in (1..).zip(raw) {
        let mut found = Vec::new();
        let name = raw
            .name
            .clone()
            .unwrap_or_else(|| AssertName::default_for(raw.metric, position));
        if !names.insert(name.clone()) {
            found.push(AssertProblem::NameTaken(name.clone()));
        }
        let start: Duration = raw.start_s.unwrap_or(Seconds::ZERO).into();
        if start >= end {
            found.push(AssertProblem::StartsAfterTheEnd { start, end });
        }
        let window = FlowWindow::new(
            start,
            raw.duration_s
                .map_or(FlowLength::UntilTheEnd, FlowLength::For),
        );
        for node in [raw.sender, raw.receiver].into_iter().flatten() {
            if !nodes.contains(&node) {
                found.push(AssertProblem::NotANode(node));
            }
        }
        for &threshold in &raw.thresholds {
            if !raw.metric.nature().takes(threshold.aggregation()) {
                found.push(AssertProblem::NotForSamples {
                    metric: raw.metric,
                    aggregation: threshold.aggregation(),
                });
            }
        }
        let metric = metric(&raw, &flows, &mut found);
        let thresholds = NonEmpty::try_from_vec(raw.thresholds);
        if thresholds.is_err() {
            found.push(AssertProblem::NoThresholds(raw.metric));
        }
        match (metric, thresholds, found.is_empty()) {
            (Some(metric), Ok(thresholds), true) => asserts.push(Assert {
                name,
                metric,
                window,
                thresholds,
            }),
            _ => problems.extend(found.into_iter().map(|p| (index.clone(), p))),
        }
    }
    NonEmpty::try_from_vec(problems).map_or(Ok(asserts), Err)
}

/// What a metric selects its samples by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Subject {
    /// A flow's datagrams or seconds, of a sender, to a receiver, or all.
    Pairs,
    /// The same, after each event of a kind.
    PairsAfterEvent,
    /// A session flow's sessions.
    Sessions,
    /// A band's seconds, or both bands'.
    Bands,
}

impl Subject {
    /// What `metric` selects by.
    const fn of(metric: MetricKind) -> Self {
        match metric {
            MetricKind::Delivered
            | MetricKind::DelayS
            | MetricKind::PdvS
            | MetricKind::GapS
            | MetricKind::ThroughputMbps => Self::Pairs,
            MetricKind::RerouteS => Self::PairsAfterEvent,
            MetricKind::Completed
            | MetricKind::HandshakeS
            | MetricKind::TtfbS
            | MetricKind::TtlbS => Self::Sessions,
            MetricKind::ControlPct | MetricKind::FloodPct | MetricKind::BusyPct => Self::Bands,
        }
    }

    /// Whether it takes `selector`.
    const fn takes(self, selector: Selector) -> bool {
        match selector {
            Selector::Flow => !matches!(self, Self::Bands),
            Selector::Sender | Selector::Receiver => {
                matches!(self, Self::Pairs | Self::PairsAfterEvent)
            }
            Selector::Event => matches!(self, Self::PairsAfterEvent),
            Selector::Band => matches!(self, Self::Bands),
        }
    }
}

/// What a flow of `metric` must hold.
const fn fits(metric: MetricKind, measure: Measure) -> bool {
    match metric {
        MetricKind::Delivered
        | MetricKind::DelayS
        | MetricKind::PdvS
        | MetricKind::GapS
        | MetricKind::RerouteS => matches!(measure, Measure::Datagrams),
        MetricKind::ThroughputMbps => matches!(measure, Measure::Datagrams | Measure::Stream),
        MetricKind::Completed | MetricKind::HandshakeS | MetricKind::TtfbS | MetricKind::TtlbS => {
            matches!(measure, Measure::Sessions)
        }
        MetricKind::ControlPct | MetricKind::FloodPct | MetricKind::BusyPct => false,
    }
}

/// The metric `raw` names, with what it selects; problems go into `found`.
fn metric(
    raw: &RawAssert,
    flows: &BTreeMap<&FlowName, Option<Measure>>,
    found: &mut Vec<AssertProblem>,
) -> Option<Metric> {
    let kind = raw.metric;
    let subject = Subject::of(kind);
    for (selector, given) in [
        (Selector::Flow, raw.flow.is_some()),
        (Selector::Sender, raw.sender.is_some()),
        (Selector::Receiver, raw.receiver.is_some()),
        (Selector::Event, raw.event.is_some()),
        (Selector::Band, raw.band.is_some()),
    ] {
        if given && !subject.takes(selector) {
            found.push(AssertProblem::NotTaken {
                metric: kind,
                selector,
            });
        }
    }
    let airtime = |measure| Metric::Airtime {
        measure,
        band: raw.band,
    };
    match kind {
        MetricKind::ControlPct => return Some(airtime(AirtimeMeasure::Control)),
        MetricKind::FloodPct => return Some(airtime(AirtimeMeasure::Flood)),
        MetricKind::BusyPct => return Some(airtime(AirtimeMeasure::Busy)),
        MetricKind::Delivered
        | MetricKind::DelayS
        | MetricKind::PdvS
        | MetricKind::GapS
        | MetricKind::RerouteS
        | MetricKind::ThroughputMbps
        | MetricKind::Completed
        | MetricKind::HandshakeS
        | MetricKind::TtfbS
        | MetricKind::TtlbS => {}
    }
    let Some(flow) = raw.flow.clone() else {
        found.push(AssertProblem::NoFlow(kind));
        return None;
    };
    match flows.get(&flow) {
        None => found.push(AssertProblem::NotAFlow {
            metric: kind,
            flow: flow.clone(),
        }),
        Some(&measure) if !measure.is_some_and(|m| fits(kind, m)) => {
            found.push(AssertProblem::WrongFlow {
                metric: kind,
                flow: flow.clone(),
                measure,
            });
        }
        Some(_) => {}
    }
    let pairs = Pairs {
        flow: flow.clone(),
        sender: raw.sender,
        receiver: raw.receiver,
    };
    let datagrams = |measure, of| Metric::Datagrams { measure, of };
    let sessions = |measure, flow| Metric::Sessions { measure, flow };
    Some(match kind {
        MetricKind::Delivered => datagrams(DatagramMeasure::Delivered, pairs),
        MetricKind::DelayS => datagrams(DatagramMeasure::Delay, pairs),
        MetricKind::PdvS => datagrams(DatagramMeasure::Pdv, pairs),
        MetricKind::GapS => datagrams(DatagramMeasure::Gap, pairs),
        MetricKind::RerouteS => {
            let Some(after) = raw.event else {
                found.push(AssertProblem::NoEvent);
                return None;
            };
            Metric::Reroute { of: pairs, after }
        }
        MetricKind::ThroughputMbps => Metric::Throughput(pairs),
        MetricKind::Completed => sessions(SessionMeasure::Completed, flow),
        MetricKind::HandshakeS => sessions(SessionMeasure::Handshake, flow),
        MetricKind::TtfbS => sessions(SessionMeasure::FirstByte, flow),
        MetricKind::TtlbS => sessions(SessionMeasure::LastByte, flow),
        MetricKind::ControlPct => airtime(AirtimeMeasure::Control),
        MetricKind::FloodPct => airtime(AirtimeMeasure::Flood),
        MetricKind::BusyPct => airtime(AirtimeMeasure::Busy),
    })
}
