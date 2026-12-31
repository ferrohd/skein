// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The asserts' check (ADR-127): each `[[assert]]` table read against the scenario's flows, its
//! `[[nodes]]` and its duration, its name given or by default and unique. A `[[compare]]` table's
//! selection is checked the same way, against each of its variants' scenarios (ADR-173).

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::{NonEmpty, both};
use skein_common::radio::Band;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::{
    Aggregation, AirtimeMeasure, Assert, AssertName, Bounded, DatagramMeasure, Interfaces,
    MetricKind, OfCategory, Pairs, RateAggregation, RateKind, RateMetric, Routes, SessionMeasure,
    SwitchCause, Threshold, TrendAggregation, TrendKind, TrendMetric, fitted,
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
    #[error("{metric}: {aggregation} does not apply to its samples, which are {}", match metric {
        MetricKind::Trend(_) => "numbers (avg, min, max, med, p(N), count)",
        MetricKind::Rate(_) => "yes or no (rate, count)",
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
        let bounded = match kind {
            MetricKind::Trend(kind) => bounded(kind, &selection, &flows, thresholds)
                .map(|(metric, thresholds)| Bounded::Trend { metric, thresholds }),
            MetricKind::Rate(kind) => bounded(kind, &selection, &flows, thresholds)
                .map(|(metric, thresholds)| Bounded::Rate { metric, thresholds }),
        };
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

/// The metric of `kind` that `selection` selects, bounded by `thresholds`, each fitted to the
/// kind's nature.
///
/// # Errors
/// Each threshold's aggregation that does not apply to the metric's samples, reported before the
/// selection's problems, then those, then [`AssertProblem::NoThresholds`] if there are none.
fn bounded<K: NatureKind>(
    kind: K,
    selection: &Selection,
    flows: &Measures<'_>,
    thresholds: Vec<Threshold>,
) -> Result<BoundedOf<K>, NonEmpty<AssertProblem>> {
    let metric = metric(kind, selection, flows);
    let Ok(thresholds) = NonEmpty::try_from_vec(thresholds) else {
        let none = NonEmpty::new(AssertProblem::NoThresholds(kind.into()));
        return both(metric, Err::<Infallible, _>(none)).map(|(_, none)| match none {});
    };
    let fit = fitted(&thresholds).map_err(|unfit| {
        unfit.mapped(|aggregation| AssertProblem::NotForSamples {
            metric: kind.into(),
            aggregation,
        })
    });
    both(fit, metric).map(|(thresholds, metric)| (metric, thresholds))
}

/// A metric of a kind `K`, bounded by thresholds on its nature's aggregations.
type BoundedOf<K> = (
    <K as NatureKind>::Metric,
    NonEmpty<Threshold<<K as NatureKind>::Aggregation>>,
);

impl Scenario {
    /// What `selection` measures in this scenario's runs, a metric of `kind`, and when: checked
    /// against its flows, its `[[nodes]]` and its duration as an assert's is (a `[[compare]]`
    /// table's, ADR-173).
    ///
    /// # Errors
    /// Every problem, in the order an assert's check finds them.
    pub(crate) fn select<K: NatureKind>(
        &self,
        kind: K,
        selection: &Selection,
    ) -> Result<(K::Metric, FlowWindow), NonEmpty<AssertProblem>> {
        let nodes = self.spec.nodes.keys().copied().collect();
        let window = when(selection, &nodes, self.spec.duration);
        let metric = metric(kind, selection, &measures(self.default.traffic()));
        both(window, metric).map(|(window, metric)| (metric, window))
    }
}

/// What the file of each flow holds, by its name.
type Measures<'f> = BTreeMap<&'f FlowName, Option<Measure>>;

/// What the file of each of `flows` holds, by its name.
fn measures(flows: &[Flow]) -> Measures<'_> {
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

/// What an assert of a metric takes, as its check reads it: what it selects its samples by, and
/// what the file of a flow it measures holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MetricSpec {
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
        const DATAGRAMS: &[Measure] = &[Measure::Datagrams];
        const DATAGRAMS_OR_STREAM: &[Measure] = &[Measure::Datagrams, Measure::Stream];
        const SESSIONS: &[Measure] = &[Measure::Sessions];
        let (subject, measures): (Subject, &[Measure]) = match self {
            Self::Rate(RateKind::Delivered) => (Subject::Pairs, DATAGRAMS),
            Self::Trend(TrendKind::DelayS | TrendKind::PdvS | TrendKind::GapS) => {
                (Subject::Pairs, DATAGRAMS)
            }
            Self::Trend(TrendKind::RerouteS) => (Subject::PairsAfterEvent, DATAGRAMS),
            Self::Trend(TrendKind::ThroughputMbps) => (Subject::Pairs, DATAGRAMS_OR_STREAM),
            Self::Rate(RateKind::Completed) => (Subject::Sessions, SESSIONS),
            Self::Trend(TrendKind::HandshakeS | TrendKind::TtfbS | TrendKind::TtlbS) => {
                (Subject::Sessions, SESSIONS)
            }
            Self::Trend(TrendKind::ControlPct | TrendKind::FloodPct | TrendKind::BusyPct) => {
                (Subject::Bands, &[])
            }
            Self::Trend(TrendKind::FormationS) => (Subject::Tables, &[]),
            Self::Trend(TrendKind::RouteSwitchS) => (Subject::RoutesAfterEvent, &[]),
            Self::Trend(TrendKind::RouteChangesPerMin) => (Subject::Routes, &[]),
            Self::Rate(RateKind::Looped) => (Subject::Originators, &[]),
            Self::Trend(TrendKind::Peers) | Self::Rate(RateKind::OnChannel) => {
                (Subject::Interfaces, &[])
            }
            Self::Trend(TrendKind::ChannelMhz) => (Subject::Channels, &[]),
            Self::Trend(TrendKind::ChannelMoveS) => (Subject::Radars, &[]),
            Self::Trend(TrendKind::Frames | TrendKind::AirtimePct) => (Subject::Categories, &[]),
        };
        MetricSpec { subject, measures }
    }

    /// Whether it takes `flow` exactly when it measures a flow: when it has measures.
    const fn takes_flow_iff_it_measures_one(self) -> bool {
        let spec = self.spec();
        let of_a_flow = !spec.measures.is_empty();
        spec.subject.takes(Selector::Flow) == of_a_flow
    }
}

// Every metric takes `flow` exactly when it measures a flow, of either nature.
const _: () = {
    let mut trends = TrendKind::VARIANTS;
    while let [kind, rest @ ..] = trends {
        assert!(MetricKind::Trend(*kind).takes_flow_iff_it_measures_one());
        trends = rest;
    }
    let mut rates = RateKind::VARIANTS;
    while let [kind, rest @ ..] = rates {
        assert!(MetricKind::Rate(*kind).takes_flow_iff_it_measures_one());
        rates = rest;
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

/// A metric's name of one nature, [`TrendKind`] or [`RateKind`]: the metric a selection of it
/// builds, and the aggregations of that metric's samples. The kind is the nature's one source: a
/// trend's builds a [`TrendMetric`] and takes a [`TrendAggregation`], so the two cannot disagree.
pub(crate) trait NatureKind: Copy + Into<MetricKind> {
    /// The metric a selection of it builds.
    type Metric;
    /// The aggregations of that metric's samples.
    type Aggregation: TryFrom<Aggregation, Error = Aggregation>;

    /// What `raw` selects of this metric: its flow, of `flows`, of a kind it measures, and the
    /// selectors it needs.
    ///
    /// # Errors
    /// A selector it needs and lacks; for a metric of a flow, a flow the scenario does not have or
    /// of a kind it does not measure, then the event it follows if it lacks one.
    fn selected(
        self,
        raw: &Selection,
        flows: &Measures<'_>,
    ) -> Result<Self::Metric, NonEmpty<AssertProblem>>;
}

impl NatureKind for TrendKind {
    type Metric = TrendMetric;
    type Aggregation = TrendAggregation;

    fn selected(
        self,
        raw: &Selection,
        flows: &Measures<'_>,
    ) -> Result<TrendMetric, NonEmpty<AssertProblem>> {
        let metric = MetricKind::Trend(self);
        let pairs = |flow| Pairs {
            flow,
            sender: raw.sender,
            receiver: raw.receiver,
        };
        let datagrams = |measure| {
            of_flow(metric, raw, flows, |flow| {
                Ok(TrendMetric::Datagrams {
                    measure,
                    of: pairs(flow),
                })
            })
        };
        let sessions = |measure| {
            of_flow(metric, raw, flows, |flow| {
                Ok(TrendMetric::Sessions { measure, flow })
            })
        };
        let airtime = |measure| {
            Ok(TrendMetric::Airtime {
                measure,
                band: raw.band,
            })
        };
        let routes = Routes {
            node: raw.node,
            originator: raw.originator,
        };
        match self {
            Self::DelayS => datagrams(DatagramMeasure::Delay),
            Self::PdvS => datagrams(DatagramMeasure::Pdv),
            Self::GapS => datagrams(DatagramMeasure::Gap),
            Self::RerouteS => of_flow(metric, raw, flows, |flow| {
                raw.event
                    .map(|after| TrendMetric::Reroute {
                        of: pairs(flow),
                        after,
                    })
                    .ok_or(AssertProblem::NoEvent(metric))
            }),
            Self::ThroughputMbps => of_flow(metric, raw, flows, |flow| {
                Ok(TrendMetric::Throughput(pairs(flow)))
            }),
            Self::HandshakeS => sessions(SessionMeasure::Handshake),
            Self::TtfbS => sessions(SessionMeasure::FirstByte),
            Self::TtlbS => sessions(SessionMeasure::LastByte),
            Self::ControlPct => airtime(AirtimeMeasure::Control),
            Self::FloodPct => airtime(AirtimeMeasure::Flood),
            Self::BusyPct => airtime(AirtimeMeasure::Busy),
            Self::FormationS => Ok(TrendMetric::Formation { node: raw.node }),
            Self::RouteSwitchS => route_switch(raw.event, routes).map_err(NonEmpty::new),
            Self::RouteChangesPerMin => Ok(TrendMetric::RouteChanges(routes)),
            Self::Peers => Ok(TrendMetric::Peers(interfaces(raw))),
            Self::ChannelMhz => {
                let needs = AssertProblem::Needs {
                    metric,
                    selector: Selector::Band,
                };
                let (node, band) = (raw.node, raw.band.ok_or_else(|| NonEmpty::new(needs))?);
                Ok(TrendMetric::ChannelMhz { node, band })
            }
            Self::ChannelMoveS => Ok(TrendMetric::ChannelMove { node: raw.node }),
            Self::Frames => of_category(metric, raw)
                .map(TrendMetric::Frames)
                .map_err(NonEmpty::new),
            Self::AirtimePct => of_category(metric, raw)
                .map(TrendMetric::CategoryAirtime)
                .map_err(NonEmpty::new),
        }
    }
}

impl NatureKind for RateKind {
    type Metric = RateMetric;
    type Aggregation = RateAggregation;

    fn selected(
        self,
        raw: &Selection,
        flows: &Measures<'_>,
    ) -> Result<RateMetric, NonEmpty<AssertProblem>> {
        let metric = MetricKind::Rate(self);
        match self {
            Self::Delivered => of_flow(metric, raw, flows, |flow| {
                Ok(RateMetric::Delivered(Pairs {
                    flow,
                    sender: raw.sender,
                    receiver: raw.receiver,
                }))
            }),
            Self::Completed => of_flow(metric, raw, flows, |flow| Ok(RateMetric::Completed(flow))),
            Self::Looped => Ok(RateMetric::Looped {
                originator: raw.originator,
            }),
            Self::OnChannel => Ok(RateMetric::OnChannel(interfaces(raw))),
        }
    }
}

/// The metric of `kind` that `raw` names, with what it selects.
///
/// # Errors
/// Each selector the metric does not take, then what [`NatureKind::selected`] refuses.
fn metric<K: NatureKind>(
    kind: K,
    raw: &Selection,
    flows: &Measures<'_>,
) -> Result<K::Metric, NonEmpty<AssertProblem>> {
    let metric = kind.into();
    let spec = metric.spec();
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
    .map(|(selector, _)| AssertProblem::NotTaken { metric, selector })
    .collect();
    let taken = NonEmpty::try_from_vec(not_taken).map_or(Ok(()), Err);
    both(taken, kind.selected(raw, flows)).map(|((), metric)| metric)
}

/// The metric of a flow `raw` selects, `metric`, made by `build` of its flow: one of `flows`, of a
/// kind the metric measures.
///
/// # Errors
/// [`AssertProblem::NoFlow`] without a flow; else a flow the scenario does not have or of a kind
/// the metric does not measure, then what `build` refuses.
fn of_flow<M>(
    metric: MetricKind,
    raw: &Selection,
    flows: &Measures<'_>,
    build: impl FnOnce(FlowName) -> Result<M, AssertProblem>,
) -> Result<M, NonEmpty<AssertProblem>> {
    let flow = raw
        .flow
        .clone()
        .ok_or_else(|| NonEmpty::new(AssertProblem::NoFlow(metric)))?;
    let measured = match flows.get(&flow) {
        None => Err(AssertProblem::NotAFlow {
            metric,
            flow: flow.clone(),
        }),
        Some(&measure) if !measure.is_some_and(|m| metric.spec().measures.contains(&m)) => {
            Err(AssertProblem::WrongFlow {
                metric,
                flow: flow.clone(),
                measure,
            })
        }
        Some(_) => Ok(()),
    };
    both(
        measured.map_err(NonEmpty::new),
        build(flow).map_err(NonEmpty::new),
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

/// The category's frames `raw` selects for `metric`.
///
/// # Errors
/// [`AssertProblem::Needs`] its category, if it has none.
const fn of_category(metric: MetricKind, raw: &Selection) -> Result<OfCategory, AssertProblem> {
    let Some(category) = raw.category else {
        return Err(AssertProblem::Needs {
            metric,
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
    let metric = MetricKind::Trend(TrendKind::RouteSwitchS);
    let event = event.ok_or(AssertProblem::NoEvent(metric))?;
    let after = SwitchCause::of(event).ok_or(AssertProblem::EventNotTaken { metric, event })?;
    Ok(TrendMetric::RouteSwitch { routes, after })
}
