// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The asserts' check (ADR-127): each `[[assert]]` table read against the scenario's flows, its
//! `[[nodes]]` and its duration, its name given or by default and unique. A `[[compare]]` table's
//! selection is checked the same way, against each of its variants' scenarios (ADR-173).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::{NonEmpty, both};
use skein_common::radio::Band;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::{
    Aggregation, AirtimeMeasure, Assert, AssertName, Bounded, DatagramMeasure, Interfaces, Metric,
    MetricKind, Nature, OfCategory, Pairs, RateMetric, Routes, SessionMeasure, SwitchCause,
    TrendMetric,
};
use crate::airtime::AirtimeCategory;
use crate::scenario::Scenario;
use crate::scenario::events::EventKind;
use crate::scenario::raw::asserts::RawAssert;
use crate::scenario::traffic::check::{StartsAfterTheEnd, window};
use crate::scenario::traffic::{Flow, FlowWindow, Measure};
use crate::scenario::values::{FlowName, Names};
use crate::units::{PositiveSeconds, Seconds};

/// What an `[[assert]]` or a `[[compare]]` table selects of its metric's samples: the metric, what
/// of it (a flow, its senders or receivers, a node's routes or those to an originator, an event
/// kind, a band, a category), and when (a window, as a flow's).
/// `N` is how it names a node: as written, or resolved into an ID.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Selection<N = NodeId> {
    pub(crate) metric: MetricKind,
    pub(crate) flow: Option<FlowName>,
    pub(crate) sender: Option<N>,
    pub(crate) receiver: Option<N>,
    pub(crate) node: Option<N>,
    pub(crate) originator: Option<N>,
    pub(crate) event: Option<EventKind>,
    pub(crate) band: Option<Band>,
    pub(crate) category: Option<AirtimeCategory>,
    pub(crate) start_s: Option<Seconds>,
    pub(crate) duration_s: Option<PositiveSeconds>,
}

/// Why an assert cannot be judged as the scenario has it.
#[derive(Debug, Clone, PartialEq, Error)]
pub(crate) enum AssertProblem {
    /// A node that is not one of the `[[nodes]]`.
    #[error("node {0} is not one of the [[nodes]] or of a group's members")]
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
    /// A metric without a selector it needs.
    #[error("{metric} needs {selector}")]
    Needs {
        /// The metric.
        metric: MetricKind,
        /// The selector.
        selector: Selector,
    },
    /// `reroute_s` or `route_switch_s` without the events it follows.
    #[error("{0} needs event, the kind of event it follows")]
    NoEvent(MetricKind),
    /// An event kind the metric does not follow.
    #[error(
        "{metric} follows no {event}: only the events that take a link or a node off routes \
         (link_cut, link_degrade, crash, node_down, reboot)"
    )]
    EventNotTaken {
        /// The metric.
        metric: MetricKind,
        /// The event kind.
        event: EventKind,
    },
    /// No thresholds.
    #[error("{0}: the list of thresholds is empty")]
    NoThresholds(MetricKind),
    /// An aggregation that does not apply to the metric's samples.
    #[error("{metric}: {aggregation} does not apply to its samples, which are {}", match metric.spec().nature {
        Nature::Trend => "numbers (avg, min, max, med, p(N), count)",
        Nature::Rate => "yes or no (rate, count)",
    })]
    NotForSamples {
        /// The metric.
        metric: MetricKind,
        /// The aggregation.
        aggregation: Aggregation,
    },
    /// A window that starts at or after the end of the run.
    #[error(transparent)]
    StartsAfterTheEnd(StartsAfterTheEnd),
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
            Self::Needs { .. } => "selector-needed",
            Self::NoEvent(_) => "no-event",
            Self::EventNotTaken { .. } => "event-not-taken",
            Self::NoThresholds(_) => "no-thresholds",
            Self::NotForSamples { .. } => "aggregation-not-for-samples",
            Self::StartsAfterTheEnd(_) => "assert-starts-after-the-end",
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
    /// `node`.
    #[strum(to_string = "node")]
    Node,
    /// `originator`.
    #[strum(to_string = "originator")]
    Originator,
    /// `event`.
    #[strum(to_string = "event")]
    Event,
    /// `band`.
    #[strum(to_string = "band")]
    Band,
    /// `category`.
    #[strum(to_string = "category")]
    Category,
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
    let flows = measures(flows);
    let mut names = Names::new();
    let mut asserts = Vec::new();
    let mut problems = Vec::new();
    for (position, (index, raw)) in (1..).zip(raw) {
        let (given, selection, thresholds) = raw.split();
        let kind = selection.metric;
        let default = || AssertName::default_for(kind, position);
        let name = names
            .name(given, default)
            .map_err(|name| NonEmpty::new(AssertProblem::NameTaken(name)));
        let window = when(&selection, nodes, end);
        let not_for_samples = |aggregation| AssertProblem::NotForSamples {
            metric: kind,
            aggregation,
        };
        // By the kind's nature, so they are reported with the selection's problems; the metric
        // built has it (`a_metric_is_built_of_its_kinds_nature`), so `Bounded::fit` refuses none.
        let nature = kind.nature();
        let unfit: Vec<AssertProblem> = thresholds
            .iter()
            .filter(|threshold| !nature.takes(threshold.aggregation()))
            .map(|threshold| not_for_samples(threshold.aggregation()))
            .collect();
        let fit = NonEmpty::try_from_vec(unfit).map_or(Ok(()), Err);
        let metric = metric(&selection, &flows);
        let thresholds = NonEmpty::try_from_vec(thresholds)
            .ok()
            .ok_or_else(|| NonEmpty::new(AssertProblem::NoThresholds(kind)));
        let bounded = both(both(fit, metric), thresholds).and_then(|(((), metric), thresholds)| {
            Bounded::fit(metric, &thresholds).map_err(|unfit| unfit.mapped(not_for_samples))
        });
        match both(both(name, window), bounded) {
            Ok(((name, window), bounded)) => asserts.push(Assert {
                name,
                window,
                bounded,
            }),
            Err(found) => problems.extend(found.into_iter().map(|p| (index.clone(), p))),
        }
    }
    NonEmpty::try_from_vec(problems).map_or(Ok(asserts), Err)
}

impl Scenario {
    /// What `selection` measures in this scenario's runs, and when: checked against its flows, its
    /// `[[nodes]]` and its duration as an assert's is (a `[[compare]]` table's, ADR-173).
    ///
    /// # Errors
    /// Every problem, in the order an assert's check finds them.
    pub(crate) fn select(
        &self,
        selection: &Selection,
    ) -> Result<(Metric, FlowWindow), NonEmpty<AssertProblem>> {
        let nodes = self.spec.nodes.keys().copied().collect();
        let window = when(selection, &nodes, self.spec.duration);
        let metric = metric(selection, &measures(self.default.traffic()));
        both(window, metric).map(|(window, metric)| (metric, window))
    }
}

/// What the file of each of `flows` holds, by its name.
fn measures(flows: &[Flow]) -> BTreeMap<&FlowName, Option<Measure>> {
    flows
        .iter()
        .map(|flow| (flow.name(), flow.traffic().measure()))
        .collect()
}

/// `selection`'s window, checked against the run's end, `end`, and the nodes it names against the
/// `[[nodes]]`, `nodes`.
///
/// # Errors
/// A window that starts at or after the end, then each node that is not one of the `[[nodes]]`.
fn when(
    selection: &Selection,
    nodes: &BTreeSet<NodeId>,
    end: Duration,
) -> Result<FlowWindow, NonEmpty<AssertProblem>> {
    let window = window(selection.start_s, selection.duration_s, end)
        .map_err(|late| NonEmpty::new(AssertProblem::StartsAfterTheEnd(late)));
    let strangers: Vec<AssertProblem> = [
        selection.sender,
        selection.receiver,
        selection.node,
        selection.originator,
    ]
    .into_iter()
    .flatten()
    .filter(|node| !nodes.contains(node))
    .map(AssertProblem::NotANode)
    .collect();
    let known = NonEmpty::try_from_vec(strangers).map_or(Ok(()), Err);
    both(window, known).map(|(window, ())| window)
}

/// What an assert of a metric takes, as its check reads it: what the metric's samples are, what it
/// selects them by, and what the file of a flow it measures holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MetricSpec {
    /// What its samples are.
    nature: Nature,
    /// What it selects them by.
    subject: Subject,
    /// What the file of a flow it measures may hold
    /// ([`Traffic::measure`](crate::scenario::Traffic::measure)): none for a metric of no flow.
    measures: &'static [Measure],
}

impl MetricKind {
    /// What an assert of this metric takes: one table of every metric (ADR-127 items 2 and 4,
    /// ADR-133 items 3 and 4, ADR-134 items 1 and 2).
    const fn spec(self) -> MetricSpec {
        use Nature::{Rate, Trend};
        const DATAGRAMS: &[Measure] = &[Measure::Datagrams];
        const DATAGRAMS_OR_STREAM: &[Measure] = &[Measure::Datagrams, Measure::Stream];
        const SESSIONS: &[Measure] = &[Measure::Sessions];
        let (nature, subject, measures): (Nature, Subject, &[Measure]) = match self {
            Self::Delivered => (Rate, Subject::Pairs, DATAGRAMS),
            Self::DelayS | Self::PdvS | Self::GapS => (Trend, Subject::Pairs, DATAGRAMS),
            Self::RerouteS => (Trend, Subject::PairsAfterEvent, DATAGRAMS),
            Self::ThroughputMbps => (Trend, Subject::Pairs, DATAGRAMS_OR_STREAM),
            Self::Completed => (Rate, Subject::Sessions, SESSIONS),
            Self::HandshakeS | Self::TtfbS | Self::TtlbS => (Trend, Subject::Sessions, SESSIONS),
            Self::ControlPct | Self::FloodPct | Self::BusyPct => (Trend, Subject::Bands, &[]),
            Self::FormationS => (Trend, Subject::Tables, &[]),
            Self::RouteSwitchS => (Trend, Subject::RoutesAfterEvent, &[]),
            Self::RouteChangesPerMin => (Trend, Subject::Routes, &[]),
            Self::Looped => (Rate, Subject::Originators, &[]),
            Self::Peers => (Trend, Subject::Interfaces, &[]),
            Self::OnChannel => (Rate, Subject::Interfaces, &[]),
            Self::ChannelMhz => (Trend, Subject::Channels, &[]),
            Self::ChannelMoveS => (Trend, Subject::Radars, &[]),
            Self::Frames | Self::AirtimePct => (Trend, Subject::Categories, &[]),
        };
        MetricSpec {
            nature,
            subject,
            measures,
        }
    }
}

impl MetricKind {
    /// What its samples are, so which aggregations apply to them.
    pub(crate) const fn nature(self) -> Nature {
        self.spec().nature
    }
}

// Every metric takes `flow` exactly when it measures a flow: when it has measures.
const _: () = {
    let mut kinds = MetricKind::VARIANTS;
    while let [kind, rest @ ..] = kinds {
        let spec = kind.spec();
        let of_a_flow = !spec.measures.is_empty();
        assert!(spec.subject.takes(Selector::Flow) == of_a_flow);
        kinds = rest;
    }
};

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
    /// A node's table, or every node's.
    Tables,
    /// A node's routes to an originator, or every node's, or to every originator.
    Routes,
    /// The same, after each event of a kind.
    RoutesAfterEvent,
    /// The routes towards an originator, or every originator.
    Originators,
    /// A node's mesh interface on a band, or every node's, or on both bands.
    Interfaces,
    /// A node's mesh interfaces on one band, or every node's.
    Channels,
    /// The radars on a node, or on every node.
    Radars,
    /// A category's frames on a band, or both, from a node or any.
    Categories,
}

impl Subject {
    /// Whether it takes `selector`.
    const fn takes(self, selector: Selector) -> bool {
        match selector {
            Selector::Flow => matches!(self, Self::Pairs | Self::PairsAfterEvent | Self::Sessions),
            Selector::Sender | Selector::Receiver => {
                matches!(self, Self::Pairs | Self::PairsAfterEvent)
            }
            Selector::Node => matches!(
                self,
                Self::Tables
                    | Self::Routes
                    | Self::RoutesAfterEvent
                    | Self::Interfaces
                    | Self::Channels
                    | Self::Radars
                    | Self::Categories
            ),
            Selector::Originator => {
                matches!(
                    self,
                    Self::Routes | Self::RoutesAfterEvent | Self::Originators
                )
            }
            Selector::Event => matches!(self, Self::PairsAfterEvent | Self::RoutesAfterEvent),
            Selector::Band => matches!(
                self,
                Self::Bands | Self::Interfaces | Self::Channels | Self::Categories
            ),
            Selector::Category => matches!(self, Self::Categories),
        }
    }
}

/// A metric of a flow, before its flow is known.
#[derive(Debug, Clone, Copy)]
enum OfFlow {
    Delivered,
    Datagrams(DatagramMeasure),
    Reroute,
    Throughput,
    Completed,
    Sessions(SessionMeasure),
}

/// The metric `raw` names, with what it selects.
///
/// # Errors
/// Each selector the metric does not take, then what [`selected`] refuses.
fn metric(
    raw: &Selection,
    flows: &BTreeMap<&FlowName, Option<Measure>>,
) -> Result<Metric, NonEmpty<AssertProblem>> {
    let kind = raw.metric;
    let spec = kind.spec();
    let not_taken: Vec<AssertProblem> = [
        (Selector::Flow, raw.flow.is_some()),
        (Selector::Sender, raw.sender.is_some()),
        (Selector::Receiver, raw.receiver.is_some()),
        (Selector::Node, raw.node.is_some()),
        (Selector::Originator, raw.originator.is_some()),
        (Selector::Event, raw.event.is_some()),
        (Selector::Band, raw.band.is_some()),
        (Selector::Category, raw.category.is_some()),
    ]
    .into_iter()
    .filter(|&(selector, given)| given && !spec.subject.takes(selector))
    .map(|(selector, _)| AssertProblem::NotTaken {
        metric: kind,
        selector,
    })
    .collect();
    let taken = NonEmpty::try_from_vec(not_taken).map_or(Ok(()), Err);
    both(taken, selected(raw, spec, flows)).map(|((), metric)| metric)
}

/// What `raw`'s metric, of `spec`, selects: its flow, of `flows`, of a kind it measures, and the
/// selectors it needs.
///
/// # Errors
/// A selector it needs and lacks; for a metric of a flow, a flow the scenario does not have or of a
/// kind it does not measure, then the event it follows if it lacks one.
fn selected(
    raw: &Selection,
    spec: MetricSpec,
    flows: &BTreeMap<&FlowName, Option<Measure>>,
) -> Result<Metric, NonEmpty<AssertProblem>> {
    let kind = raw.metric;
    let trend = |metric| Ok(Metric::Trend(metric));
    let airtime = |measure| TrendMetric::Airtime {
        measure,
        band: raw.band,
    };
    let routes = Routes {
        node: raw.node,
        originator: raw.originator,
    };
    let of_flow = match kind {
        MetricKind::ControlPct => return trend(airtime(AirtimeMeasure::Control)),
        MetricKind::FloodPct => return trend(airtime(AirtimeMeasure::Flood)),
        MetricKind::BusyPct => return trend(airtime(AirtimeMeasure::Busy)),
        MetricKind::FormationS => return trend(TrendMetric::Formation { node: raw.node }),
        MetricKind::RouteChangesPerMin => return trend(TrendMetric::RouteChanges(routes)),
        MetricKind::Looped => {
            let originator = raw.originator;
            return Ok(Metric::Rate(RateMetric::Looped { originator }));
        }
        MetricKind::RouteSwitchS => {
            return route_switch(raw.event, routes)
                .map(Metric::Trend)
                .map_err(NonEmpty::new);
        }
        MetricKind::Peers => return trend(TrendMetric::Peers(interfaces(raw))),
        MetricKind::OnChannel => return Ok(Metric::Rate(RateMetric::OnChannel(interfaces(raw)))),
        MetricKind::ChannelMhz => {
            let needs = AssertProblem::Needs {
                metric: kind,
                selector: Selector::Band,
            };
            let (node, band) = (raw.node, raw.band.ok_or_else(|| NonEmpty::new(needs))?);
            return trend(TrendMetric::ChannelMhz { node, band });
        }
        MetricKind::ChannelMoveS => return trend(TrendMetric::ChannelMove { node: raw.node }),
        MetricKind::Frames => {
            return of_category(raw)
                .map(|of| Metric::Trend(TrendMetric::Frames(of)))
                .map_err(NonEmpty::new);
        }
        MetricKind::AirtimePct => {
            return of_category(raw)
                .map(|of| Metric::Trend(TrendMetric::CategoryAirtime(of)))
                .map_err(NonEmpty::new);
        }
        MetricKind::Delivered => OfFlow::Delivered,
        MetricKind::DelayS => OfFlow::Datagrams(DatagramMeasure::Delay),
        MetricKind::PdvS => OfFlow::Datagrams(DatagramMeasure::Pdv),
        MetricKind::GapS => OfFlow::Datagrams(DatagramMeasure::Gap),
        MetricKind::RerouteS => OfFlow::Reroute,
        MetricKind::ThroughputMbps => OfFlow::Throughput,
        MetricKind::Completed => OfFlow::Completed,
        MetricKind::HandshakeS => OfFlow::Sessions(SessionMeasure::Handshake),
        MetricKind::TtfbS => OfFlow::Sessions(SessionMeasure::FirstByte),
        MetricKind::TtlbS => OfFlow::Sessions(SessionMeasure::LastByte),
    };
    let flow = raw
        .flow
        .clone()
        .ok_or_else(|| NonEmpty::new(AssertProblem::NoFlow(kind)))?;
    let measured = match flows.get(&flow) {
        None => Err(AssertProblem::NotAFlow {
            metric: kind,
            flow: flow.clone(),
        }),
        Some(&measure) if !measure.is_some_and(|m| spec.measures.contains(&m)) => {
            Err(AssertProblem::WrongFlow {
                metric: kind,
                flow: flow.clone(),
                measure,
            })
        }
        Some(_) => Ok(()),
    };
    let pairs = Pairs {
        flow: flow.clone(),
        sender: raw.sender,
        receiver: raw.receiver,
    };
    let metric = match of_flow {
        OfFlow::Delivered => Ok(Metric::Rate(RateMetric::Delivered(pairs))),
        OfFlow::Datagrams(measure) => {
            Ok(Metric::Trend(TrendMetric::Datagrams { measure, of: pairs }))
        }
        OfFlow::Reroute => raw
            .event
            .map(|after| Metric::Trend(TrendMetric::Reroute { of: pairs, after }))
            .ok_or(AssertProblem::NoEvent(kind)),
        OfFlow::Throughput => Ok(Metric::Trend(TrendMetric::Throughput(pairs))),
        OfFlow::Completed => Ok(Metric::Rate(RateMetric::Completed(flow))),
        OfFlow::Sessions(measure) => Ok(Metric::Trend(TrendMetric::Sessions { measure, flow })),
    };
    both(
        measured.map_err(NonEmpty::new),
        metric.map_err(NonEmpty::new),
    )
    .map(|((), metric)| metric)
}

/// The interfaces `raw` selects.
const fn interfaces(raw: &Selection) -> Interfaces {
    Interfaces {
        node: raw.node,
        band: raw.band,
    }
}

/// The category's frames `raw` selects.
///
/// # Errors
/// [`AssertProblem::Needs`] its category, if it has none.
const fn of_category(raw: &Selection) -> Result<OfCategory, AssertProblem> {
    let Some(category) = raw.category else {
        return Err(AssertProblem::Needs {
            metric: raw.metric,
            selector: Selector::Category,
        });
    };
    Ok(OfCategory {
        category,
        node: raw.node,
        band: raw.band,
    })
}

/// `route_switch_s` of `routes` after events of `event`'s kind, which must take a link or a node
/// off routes.
///
/// # Errors
/// [`AssertProblem::NoEvent`] without an event, [`AssertProblem::EventNotTaken`] for one that takes
/// nothing off routes.
fn route_switch(event: Option<EventKind>, routes: Routes) -> Result<TrendMetric, AssertProblem> {
    let metric = MetricKind::RouteSwitchS;
    let event = event.ok_or(AssertProblem::NoEvent(metric))?;
    let after = SwitchCause::of(event).ok_or(AssertProblem::EventNotTaken { metric, event })?;
    Ok(TrendMetric::RouteSwitch { routes, after })
}
