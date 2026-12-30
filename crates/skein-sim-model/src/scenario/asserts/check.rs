// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The asserts' check (ADR-127): each `[[assert]]` table read against the scenario's flows, its
//! `[[nodes]]` and its duration, its name given or by default and unique. A `[[compare]]` table's
//! selection is checked the same way, against each of its variants' scenarios (ADR-173).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use skein_common::regulatory::Band;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::{
    Aggregation, AirtimeMeasure, Assert, AssertName, DatagramMeasure, Interfaces, Metric,
    MetricKind, Nature, OfCategory, Pairs, Routes, SessionMeasure, SwitchCause,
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
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Selection {
    pub(crate) metric: MetricKind,
    pub(crate) flow: Option<FlowName>,
    pub(crate) sender: Option<NodeId>,
    pub(crate) receiver: Option<NodeId>,
    pub(crate) node: Option<NodeId>,
    pub(crate) originator: Option<NodeId>,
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
        let mut found = Vec::new();
        let default = || AssertName::default_for(selection.metric, position);
        let name = names
            .name(given, default)
            .inspect_err(|name| found.push(AssertProblem::NameTaken(name.clone())))
            .ok();
        let window = when(&selection, nodes, end, &mut found);
        let nature = selection.metric.nature();
        for &threshold in &thresholds {
            if !nature.takes(threshold.aggregation()) {
                found.push(AssertProblem::NotForSamples {
                    metric: selection.metric,
                    aggregation: threshold.aggregation(),
                });
            }
        }
        let metric = metric(&selection, &flows, &mut found);
        let thresholds = NonEmpty::try_from_vec(thresholds);
        if thresholds.is_err() {
            found.push(AssertProblem::NoThresholds(selection.metric));
        }
        match (name, window, metric, thresholds, found.is_empty()) {
            (Some(name), Some(window), Some(metric), Ok(thresholds), true) => {
                asserts.push(Assert {
                    name,
                    metric,
                    window,
                    thresholds,
                });
            }
            _ => problems.extend(found.into_iter().map(|p| (index.clone(), p))),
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
        let mut found = Vec::new();
        let nodes = self.nodes.keys().copied().collect();
        let window = when(selection, &nodes, self.duration, &mut found);
        let metric = metric(selection, &measures(&self.traffic), &mut found);
        match (metric, window, NonEmpty::try_from_vec(found)) {
            (Some(metric), Some(window), Err(_none)) => Ok((metric, window)),
            (_, _, Ok(problems)) => Err(problems),
            (None, _, Err(_none)) | (_, None, Err(_none)) => {
                unreachable!("`metric` and `when` leave a part out only with its problem")
            }
        }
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
/// `[[nodes]]`, `nodes`; problems go into `found`.
fn when(
    selection: &Selection,
    nodes: &BTreeSet<NodeId>,
    end: Duration,
    found: &mut Vec<AssertProblem>,
) -> Option<FlowWindow> {
    let window = window(selection.start_s, selection.duration_s, end)
        .inspect_err(|&late| found.push(AssertProblem::StartsAfterTheEnd(late)))
        .ok();
    for node in [
        selection.sender,
        selection.receiver,
        selection.node,
        selection.originator,
    ]
    .into_iter()
    .flatten()
    {
        if !nodes.contains(&node) {
            found.push(AssertProblem::NotANode(node));
        }
    }
    window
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
    Datagrams(DatagramMeasure),
    Reroute,
    Throughput,
    Sessions(SessionMeasure),
}

/// The metric `raw` names, with what it selects; problems go into `found`.
#[expect(
    clippy::too_many_lines,
    reason = "an arm per metric, each building what the metric selects"
)]
fn metric(
    raw: &Selection,
    flows: &BTreeMap<&FlowName, Option<Measure>>,
    found: &mut Vec<AssertProblem>,
) -> Option<Metric> {
    let kind = raw.metric;
    let spec = kind.spec();
    for (selector, given) in [
        (Selector::Flow, raw.flow.is_some()),
        (Selector::Sender, raw.sender.is_some()),
        (Selector::Receiver, raw.receiver.is_some()),
        (Selector::Node, raw.node.is_some()),
        (Selector::Originator, raw.originator.is_some()),
        (Selector::Event, raw.event.is_some()),
        (Selector::Band, raw.band.is_some()),
        (Selector::Category, raw.category.is_some()),
    ] {
        if given && !spec.subject.takes(selector) {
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
    let routes = Routes {
        node: raw.node,
        originator: raw.originator,
    };
    let of_flow = match kind {
        MetricKind::ControlPct => return Some(airtime(AirtimeMeasure::Control)),
        MetricKind::FloodPct => return Some(airtime(AirtimeMeasure::Flood)),
        MetricKind::BusyPct => return Some(airtime(AirtimeMeasure::Busy)),
        MetricKind::FormationS => return Some(Metric::Formation { node: raw.node }),
        MetricKind::RouteChangesPerMin => return Some(Metric::RouteChanges(routes)),
        MetricKind::Looped => {
            return Some(Metric::Looped {
                originator: raw.originator,
            });
        }
        MetricKind::RouteSwitchS => return route_switch(raw.event, routes, found),
        MetricKind::Peers => return Some(Metric::Peers(interfaces(raw))),
        MetricKind::OnChannel => return Some(Metric::OnChannel(interfaces(raw))),
        MetricKind::ChannelMhz => {
            let Some(band) = raw.band else {
                found.push(AssertProblem::Needs {
                    metric: kind,
                    selector: Selector::Band,
                });
                return None;
            };
            return Some(Metric::ChannelMhz {
                node: raw.node,
                band,
            });
        }
        MetricKind::ChannelMoveS => return Some(Metric::ChannelMove { node: raw.node }),
        MetricKind::Frames => return of_category(raw, found).map(Metric::Frames),
        MetricKind::AirtimePct => return of_category(raw, found).map(Metric::CategoryAirtime),
        MetricKind::Delivered => OfFlow::Datagrams(DatagramMeasure::Delivered),
        MetricKind::DelayS => OfFlow::Datagrams(DatagramMeasure::Delay),
        MetricKind::PdvS => OfFlow::Datagrams(DatagramMeasure::Pdv),
        MetricKind::GapS => OfFlow::Datagrams(DatagramMeasure::Gap),
        MetricKind::RerouteS => OfFlow::Reroute,
        MetricKind::ThroughputMbps => OfFlow::Throughput,
        MetricKind::Completed => OfFlow::Sessions(SessionMeasure::Completed),
        MetricKind::HandshakeS => OfFlow::Sessions(SessionMeasure::Handshake),
        MetricKind::TtfbS => OfFlow::Sessions(SessionMeasure::FirstByte),
        MetricKind::TtlbS => OfFlow::Sessions(SessionMeasure::LastByte),
    };
    let Some(flow) = raw.flow.clone() else {
        found.push(AssertProblem::NoFlow(kind));
        return None;
    };
    match flows.get(&flow) {
        None => found.push(AssertProblem::NotAFlow {
            metric: kind,
            flow: flow.clone(),
        }),
        Some(&measure) if !measure.is_some_and(|m| spec.measures.contains(&m)) => {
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
    Some(match of_flow {
        OfFlow::Datagrams(measure) => Metric::Datagrams { measure, of: pairs },
        OfFlow::Reroute => {
            let Some(after) = raw.event else {
                found.push(AssertProblem::NoEvent(kind));
                return None;
            };
            Metric::Reroute { of: pairs, after }
        }
        OfFlow::Throughput => Metric::Throughput(pairs),
        OfFlow::Sessions(measure) => Metric::Sessions { measure, flow },
    })
}

/// The interfaces `raw` selects.
const fn interfaces(raw: &Selection) -> Interfaces {
    Interfaces {
        node: raw.node,
        band: raw.band,
    }
}

/// The category's frames `raw` selects; its category is required, a problem into `found` if
/// missing.
fn of_category(raw: &Selection, found: &mut Vec<AssertProblem>) -> Option<OfCategory> {
    let Some(category) = raw.category else {
        found.push(AssertProblem::Needs {
            metric: raw.metric,
            selector: Selector::Category,
        });
        return None;
    };
    Some(OfCategory {
        category,
        node: raw.node,
        band: raw.band,
    })
}

/// `route_switch_s` of `routes` after events of `event`'s kind, which must take a link or a node
/// off routes; problems go into `found`.
fn route_switch(
    event: Option<EventKind>,
    routes: Routes,
    found: &mut Vec<AssertProblem>,
) -> Option<Metric> {
    let metric = MetricKind::RouteSwitchS;
    let Some(event) = event else {
        found.push(AssertProblem::NoEvent(metric));
        return None;
    };
    let Some(after) = SwitchCause::of(event) else {
        found.push(AssertProblem::EventNotTaken { metric, event });
        return None;
    };
    Some(Metric::RouteSwitch { routes, after })
}
