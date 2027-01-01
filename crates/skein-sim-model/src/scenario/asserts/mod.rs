// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A scenario's asserts (ADR-127, ADR-133): what a run must measure, judged when it ends
//! ([`verdict`](crate::verdict)). Each `[[assert]]` table names a metric, what of it to take
//! (a flow, its senders or receivers, a node's routes or those to an originator, an event kind, a
//! band) and when (a window, as a flow's), and bounds on aggregations of its samples, as k6 writes
//! thresholds: `p(95) < 1.5`.
//!
//! - **Aggregations:** `avg`, `min`, `max`, `med`, `p(N)` and `count` of a trend (each sample a
//!   number); `rate` and `count` of a rate (each sample yes or no). `med` is `p(50)`; every `p(N)`
//!   is the nearest rank: the ⌈N·n/100⌉-th smallest of n samples.
//! - **Comparisons:** `<`, `<=`, `>`, `>=` and `==`.

use std::fmt;
use std::str::FromStr;

use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName, is_word_list};
use skein_common::non_empty::{NonEmpty, both};
use skein_common::radio::Band;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::events::EventKind;
use super::traffic::FlowWindow;
use super::values::{FlowName, NAME_MAX_BYTES, default_name};
use crate::airtime::AirtimeCategory;

pub(super) mod check;

/// An assert: its name, what it measures, when, and the bounds the measure must keep.
#[derive(Debug, Clone, PartialEq)]
pub struct Assert {
    pub(crate) name: AssertName,
    pub(crate) window: FlowWindow,
    pub(crate) bounded: Bounded,
}

impl Assert {
    /// Its name.
    #[must_use]
    pub const fn name(&self) -> &AssertName {
        &self.name
    }

    /// What it measures.
    #[must_use]
    pub const fn metric(&self) -> MetricRef<'_> {
        match &self.bounded {
            Bounded::Trend { metric, .. } => MetricRef::Trend(metric),
            Bounded::Rate { metric, .. } => MetricRef::Rate(metric),
        }
    }

    /// When: its samples are those of this window, from the run's t = 0.
    #[must_use]
    pub(crate) const fn window(&self) -> FlowWindow {
        self.window
    }

    /// Its metric with its bounds, each judged on its own.
    #[must_use]
    pub(crate) const fn bounded(&self) -> &Bounded {
        &self.bounded
    }

    /// The bounds, in its order, as its table writes them.
    pub(crate) fn thresholds(&self) -> Vec<Threshold> {
        match &self.bounded {
            Bounded::Trend { thresholds, .. } => thresholds.iter().map(|t| t.general()).collect(),
            Bounded::Rate { thresholds, .. } => thresholds.iter().map(|t| t.general()).collect(),
        }
    }
}

impl fmt::Display for Assert {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}{}: ", self.name, self.metric(), self.window)?;
        for (i, threshold) in self.thresholds().iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{threshold}")?;
        }
        Ok(())
    }
}

/// An assert's metric with its thresholds, each on an aggregation of the samples of the metric's
/// nature.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Bounded {
    /// A metric of numbers, bounded on aggregations of numbers.
    Trend {
        /// The metric.
        metric: TrendMetric,
        /// The bounds.
        thresholds: NonEmpty<Threshold<TrendAggregation>>,
    },
    /// A metric of yes or no, bounded on aggregations of yes or no.
    Rate {
        /// The metric.
        metric: RateMetric,
        /// The bounds.
        thresholds: NonEmpty<Threshold<RateAggregation>>,
    },
}

/// `thresholds`, each on an aggregation of a nature's, `A`.
///
/// # Errors
/// Each aggregation that is not one of `A`'s, in their order.
pub(super) fn fitted<A: TryFrom<Aggregation, Error = Aggregation>>(
    thresholds: &NonEmpty<Threshold>,
) -> Result<NonEmpty<Threshold<A>>, NonEmpty<Aggregation>> {
    let first = thresholds.first().fit().map(NonEmpty::new);
    thresholds[1..]
        .iter()
        .fold(first.map_err(NonEmpty::new), |fitted, threshold| {
            both(fitted, threshold.fit().map_err(NonEmpty::new)).map(|(mut fitted, threshold)| {
                fitted.push(threshold);
                fitted
            })
        })
}

/// An assert's name: lowercase letters and digits in words joined by single hyphens, as a flow's.
/// Without one, an assert is `<metric>-<n>`, the metric with hyphens for underscores, n its
/// position among the asserts from 1 (`reroute-s-1`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct AssertName(String);

impl TryFrom<String> for AssertName {
    type Error = AssertNameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.len() <= ASSERT_NAME_MAX_BYTES && is_word_list(name.as_bytes()) {
            Ok(Self(name))
        } else {
            Err(AssertNameError(name))
        }
    }
}

impl fmt::Display for AssertName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An assert name that is not a lowercase, hyphenated word list, or too long.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "an assert name is lowercase letters and digits in words joined by single hyphens, at most \
     {ASSERT_NAME_MAX_BYTES} bytes: {0:?}"
)]
pub struct AssertNameError(String);

/// What an assert's plot file name adds to its name: the plot is SVG (ADR-135).
const PLOT_FILE_SUFFIX: &str = ".svg";

/// The longest assert name, whose plot's file name ([`AssertName::plot_file_name`]) is one path
/// component.
const ASSERT_NAME_MAX_BYTES: usize = NAME_MAX_BYTES - PLOT_FILE_SUFFIX.len();

impl AssertName {
    /// The name.
    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// The name of the assert's plot file in the report's `plots/`: `<name>.svg` (ADR-135), at
    /// most `NAME_MAX` bytes.
    #[must_use]
    pub fn plot_file_name(&self) -> String {
        format!("{}{PLOT_FILE_SUFFIX}", self.0)
    }

    /// The name of an assert without one.
    pub(super) fn default_for(metric: MetricKind, position: usize) -> Self {
        Self(default_name(metric.into(), position))
    }
}

/// A metric, borrowed: what an assert or a comparison measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricRef<'m> {
    /// Its samples are numbers.
    Trend(&'m TrendMetric),
    /// Its samples are yes or no.
    Rate(&'m RateMetric),
}

impl<'m> MetricRef<'m> {
    /// Its name in a scenario.
    #[must_use]
    pub const fn kind(self) -> MetricKind {
        match self {
            Self::Trend(metric) => MetricKind::Trend(metric.kind()),
            Self::Rate(metric) => MetricKind::Rate(metric.kind()),
        }
    }

    /// The flow it measures, if it measures one.
    #[must_use]
    pub const fn flow(self) -> Option<&'m FlowName> {
        match self {
            Self::Trend(metric) => metric.flow(),
            Self::Rate(metric) => metric.flow(),
        }
    }
}

impl fmt::Display for MetricRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Trend(metric) => metric.fmt(f),
            Self::Rate(metric) => metric.fmt(f),
        }
    }
}

/// A metric whose samples are numbers, in its unit, with what it takes of the run. Each variant
/// takes only what its metric can select.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrendMetric {
    /// A measure of a datagram flow's datagrams.
    Datagrams {
        /// Which.
        measure: DatagramMeasure,
        /// Of which datagrams.
        of: Pairs,
    },
    /// The longest silence of a datagram flow's arrivals after each event of a kind:
    /// `reroute_s`, RFC 6412's loss-of-connectivity period.
    Reroute {
        /// Of which datagrams.
        of: Pairs,
        /// After events of this kind.
        after: EventKind,
    },
    /// What a datagram flow's receivers, or a stream flow's, get each second: `throughput_mbps`.
    Throughput(Pairs),
    /// A time of a session flow's sessions.
    Sessions {
        /// Which.
        measure: SessionMeasure,
        /// The flow.
        flow: FlowName,
    },
    /// A share of each band's airtime each second.
    Airtime {
        /// Which.
        measure: AirtimeMeasure,
        /// One band, or both.
        band: Option<Band>,
    },
    /// When each node's table first holds a route to every other node of the run:
    /// `formation_s` (T1).
    Formation {
        /// Only this node's table.
        node: Option<NodeId>,
    },
    /// How long each route through an event's link or node kept going through it: `route_switch_s`
    /// (T3, T12).
    RouteSwitch {
        /// Which routes.
        routes: Routes,
        /// After events of this kind.
        after: SwitchCause,
    },
    /// How often each route changed its next hop or band, per minute: `route_changes_per_min`
    /// (T15).
    RouteChanges(Routes),
    /// The established peers of each mesh interface at each dump: `peers`.
    Peers(Interfaces),
    /// The primary frequency of a band's mesh interfaces at each dump on a channel: `channel_mhz`
    /// (T24).
    ChannelMhz {
        /// Only this node's.
        node: Option<NodeId>,
        /// The band.
        band: Band,
    },
    /// How long after each radar its node's `mesh5` stayed on the channel it was on:
    /// `channel_move_s`, EN 301 893's Channel Move Time (T24).
    ChannelMove {
        /// Only the radars on this node.
        node: Option<NodeId>,
    },
    /// A category's frames each band-second: `frames` (T25, T7).
    Frames(OfCategory),
    /// A category's share of each band-second's airtime: `airtime_pct` (T11).
    CategoryAirtime(OfCategory),
}

impl TrendMetric {
    /// Its name in a scenario.
    #[must_use]
    pub const fn kind(&self) -> TrendKind {
        match self {
            Self::Datagrams { measure, .. } => match measure {
                DatagramMeasure::Delay => TrendKind::DelayS,
                DatagramMeasure::Pdv => TrendKind::PdvS,
                DatagramMeasure::Gap => TrendKind::GapS,
            },
            Self::Reroute { .. } => TrendKind::RerouteS,
            Self::Throughput(_) => TrendKind::ThroughputMbps,
            Self::Sessions { measure, .. } => match measure {
                SessionMeasure::Handshake => TrendKind::HandshakeS,
                SessionMeasure::FirstByte => TrendKind::TtfbS,
                SessionMeasure::LastByte => TrendKind::TtlbS,
            },
            Self::Airtime { measure, .. } => match measure {
                AirtimeMeasure::Control => TrendKind::ControlPct,
                AirtimeMeasure::Flood => TrendKind::FloodPct,
                AirtimeMeasure::Busy => TrendKind::BusyPct,
            },
            Self::Formation { .. } => TrendKind::FormationS,
            Self::RouteSwitch { .. } => TrendKind::RouteSwitchS,
            Self::RouteChanges(_) => TrendKind::RouteChangesPerMin,
            Self::Peers(_) => TrendKind::Peers,
            Self::ChannelMhz { .. } => TrendKind::ChannelMhz,
            Self::ChannelMove { .. } => TrendKind::ChannelMoveS,
            Self::Frames(_) => TrendKind::Frames,
            Self::CategoryAirtime(_) => TrendKind::AirtimePct,
        }
    }

    /// The flow it measures, if it measures one.
    #[must_use]
    pub const fn flow(&self) -> Option<&FlowName> {
        match self {
            Self::Datagrams { of, .. } | Self::Reroute { of, .. } | Self::Throughput(of) => {
                Some(&of.flow)
            }
            Self::Sessions { flow, .. } => Some(flow),
            Self::Airtime { .. }
            | Self::Formation { .. }
            | Self::RouteSwitch { .. }
            | Self::RouteChanges(_)
            | Self::Peers(_)
            | Self::ChannelMhz { .. }
            | Self::ChannelMove { .. }
            | Self::Frames(_)
            | Self::CategoryAirtime(_) => None,
        }
    }

    /// The kind of event each of its samples follows, if they follow events.
    #[must_use]
    pub(crate) const fn follows(&self) -> Option<EventKind> {
        match self {
            Self::Reroute { after, .. } => Some(*after),
            Self::RouteSwitch { after, .. } => Some(after.kind()),
            Self::ChannelMove { .. } => Some(EventKind::Radar),
            Self::Datagrams { .. }
            | Self::Throughput(_)
            | Self::Sessions { .. }
            | Self::Airtime { .. }
            | Self::Formation { .. }
            | Self::RouteChanges(_)
            | Self::Peers(_)
            | Self::ChannelMhz { .. }
            | Self::Frames(_)
            | Self::CategoryAirtime(_) => None,
        }
    }
}

impl fmt::Display for TrendMetric {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::Datagrams { of, .. } | Self::Throughput(of) => write!(f, "{kind} of {of}"),
            Self::Reroute { of, after } => write!(f, "{kind} of {of} after each {after}"),
            Self::Sessions { flow, .. } => write!(f, "{kind} of flow {flow}"),
            Self::Airtime {
                band: Some(band), ..
            } => write!(f, "{kind} of {band}"),
            Self::Airtime { band: None, .. } => write!(f, "{kind} of both bands"),
            Self::Formation { node: Some(node) } => write!(f, "{kind} of node {node}"),
            Self::Formation { node: None } => write!(f, "{kind} of every node"),
            Self::RouteSwitch { routes, after } => {
                write!(f, "{kind} of {routes} after each {after}")
            }
            Self::RouteChanges(routes) => write!(f, "{kind} of {routes}"),
            Self::Peers(of) => write!(f, "{kind} of {of}"),
            Self::ChannelMhz {
                node: Some(node),
                band,
            } => write!(f, "{kind} of node {node}'s {band}"),
            Self::ChannelMhz { node: None, band } => write!(f, "{kind} of every node's {band}"),
            Self::ChannelMove { node: Some(node) } => {
                write!(f, "{kind} after each radar on node {node}")
            }
            Self::ChannelMove { node: None } => write!(f, "{kind} after each radar"),
            Self::Frames(of) | Self::CategoryAirtime(of) => write!(f, "{kind} of {of}"),
        }
    }
}

/// A metric whose samples are yes or no, with what it takes of the run. Each variant takes only
/// what its metric can select.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RateMetric {
    /// Whether each expected receiver got each datagram of a datagram flow sent in the window:
    /// `delivered`.
    Delivered(Pairs),
    /// Whether each session of a session flow started in the window completed: `completed`.
    Completed(FlowName),
    /// Whether the next hops towards an originator ran in a loop the second before had too, each
    /// second: `looped` (T12, ADR-205).
    Looped {
        /// Only the loops towards this originator.
        originator: Option<NodeId>,
    },
    /// Whether each mesh interface is on a channel at each dump: `on_channel` (T24).
    OnChannel(Interfaces),
}

impl RateMetric {
    /// Its name in a scenario.
    #[must_use]
    pub const fn kind(&self) -> RateKind {
        match self {
            Self::Delivered(_) => RateKind::Delivered,
            Self::Completed(_) => RateKind::Completed,
            Self::Looped { .. } => RateKind::Looped,
            Self::OnChannel(_) => RateKind::OnChannel,
        }
    }

    /// The flow it measures, if it measures one.
    #[must_use]
    pub const fn flow(&self) -> Option<&FlowName> {
        match self {
            Self::Delivered(of) => Some(&of.flow),
            Self::Completed(flow) => Some(flow),
            Self::Looped { .. } | Self::OnChannel(_) => None,
        }
    }
}

impl fmt::Display for RateMetric {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::Delivered(of) => write!(f, "{kind} of {of}"),
            Self::Completed(flow) => write!(f, "{kind} of flow {flow}"),
            Self::Looped {
                originator: Some(originator),
            } => write!(f, "{kind} towards node {originator}"),
            Self::Looped { originator: None } => write!(f, "{kind} towards every node"),
            Self::OnChannel(of) => write!(f, "{kind} of {of}"),
        }
    }
}

/// A node's mesh interface on a band, or every node's, or on both bands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interfaces {
    /// Only this node's.
    pub(crate) node: Option<NodeId>,
    /// Only on this band.
    pub(crate) band: Option<Band>,
}

impl fmt::Display for Interfaces {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.node {
            Some(node) => write!(f, "node {node}'s")?,
            None => f.write_str("every node's")?,
        }
        match self.band {
            Some(band) => write!(f, " {band}"),
            None => f.write_str(" interfaces"),
        }
    }
}

/// A category's frames on a band, or both, from one transmitter or any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OfCategory {
    /// The category.
    pub(crate) category: AirtimeCategory,
    /// Only those this node sent.
    pub(crate) node: Option<NodeId>,
    /// Only on this band.
    pub(crate) band: Option<Band>,
}

impl fmt::Display for OfCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.category)?;
        if let Some(node) = self.node {
            write!(f, " from node {node}")?;
        }
        match self.band {
            Some(band) => write!(f, " on {band}"),
            None => f.write_str(" on both bands"),
        }
    }
}

/// The routes of a node's table to an originator, or of every node, or to every originator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Routes {
    /// Only this node's routes.
    pub(crate) node: Option<NodeId>,
    /// Only the routes to this originator.
    pub(crate) originator: Option<NodeId>,
}

impl fmt::Display for Routes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.node {
            Some(node) => write!(f, "node {node}'s routes")?,
            None => f.write_str("every route")?,
        }
        match self.originator {
            Some(originator) => write!(f, " to node {originator}"),
            None => Ok(()),
        }
    }
}

/// The kinds of event a route switches after (T12's dead link, degraded link and node crash, and a
/// gray link, ADR-213): those that take a link or a node off a route. The text form is the event
/// kind's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, VariantArray)]
pub enum SwitchCause {
    /// [`EventKind::LinkCut`]: the routes over the link.
    LinkCut,
    /// [`EventKind::LinkDegrade`]: the routes over the link.
    LinkDegrade,
    /// [`EventKind::LinkGray`]: the routes over the link, which carries no unicast data while its
    /// hellos pass (ADR-204).
    LinkGray,
    /// [`EventKind::Crash`]: the routes through the node.
    Crash,
    /// [`EventKind::NodeDown`]: the routes through the node.
    NodeDown,
    /// [`EventKind::Reboot`]: the routes through the node.
    Reboot,
}

impl fmt::Display for SwitchCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind().fmt(f)
    }
}

impl SwitchCause {
    /// The event kind.
    #[must_use]
    pub(crate) const fn kind(self) -> EventKind {
        match self {
            Self::LinkCut => EventKind::LinkCut,
            Self::LinkDegrade => EventKind::LinkDegrade,
            Self::LinkGray => EventKind::LinkGray,
            Self::Crash => EventKind::Crash,
            Self::NodeDown => EventKind::NodeDown,
            Self::Reboot => EventKind::Reboot,
        }
    }

    /// The cause an event of `kind` is, if it takes a link or a node off routes.
    #[must_use]
    pub(crate) const fn of(kind: EventKind) -> Option<Self> {
        match kind {
            EventKind::LinkCut => Some(Self::LinkCut),
            EventKind::LinkDegrade => Some(Self::LinkDegrade),
            EventKind::LinkGray => Some(Self::LinkGray),
            EventKind::Crash => Some(Self::Crash),
            EventKind::NodeDown => Some(Self::NodeDown),
            EventKind::Reboot => Some(Self::Reboot),
            EventKind::NodeUp
            | EventKind::Radar
            | EventKind::UplinkDown
            | EventKind::UplinkUp
            | EventKind::UplinkUnreachable
            | EventKind::EudAttach
            | EventKind::EudDetach
            | EventKind::LinkRestore
            | EventKind::JamBand => None,
        }
    }
}

/// What a datagram metric of numbers measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatagramMeasure {
    /// Each received datagram's one-way delay: `delay_s`.
    Delay,
    /// Each received datagram's delay less the lowest of its sender and receiver in the window:
    /// `pdv_s`, RFC 5481's packet delay variation.
    Pdv,
    /// Each silence between two arrivals at a receiver from a sender: `gap_s`.
    Gap,
}

/// What a session metric of numbers measures: a time from each session's start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionMeasure {
    /// When each session's handshake ended, from its start: `handshake_s`.
    Handshake,
    /// When each session's response began to arrive: `ttfb_s`.
    FirstByte,
    /// When each session's response arrived whole: `ttlb_s`.
    LastByte,
}

/// What an airtime metric measures (`channel.csv`, ADR-113).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirtimeMeasure {
    /// The control traffic's share (REQ-NET-06): `control_pct`.
    Control,
    /// The floods' share: `flood_pct`.
    Flood,
    /// The medium's busy share: `busy_pct`.
    Busy,
}

/// A flow's datagrams of one sender, or to one receiver, or all of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairs {
    /// The flow.
    pub(crate) flow: FlowName,
    /// Only its datagrams from this node.
    pub(crate) sender: Option<NodeId>,
    /// Only those to, or received by, this node.
    pub(crate) receiver: Option<NodeId>,
}

impl fmt::Display for Pairs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "flow {}", self.flow)?;
        if let Some(sender) = self.sender {
            write!(f, " from node {sender}")?;
        }
        if let Some(receiver) = self.receiver {
            write!(f, " to node {receiver}")?;
        }
        Ok(())
    }
}

/// A metric's name, which a `[[assert]]` or a `[[compare]]` table's `metric` gives: a trend's or a
/// rate's, so the kind is the one source of its metric's nature, which decides the aggregations
/// that apply. The text form is the name; the unit is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(try_from = "String")]
pub enum MetricKind {
    /// A metric whose samples are numbers.
    Trend(TrendKind),
    /// A metric whose samples are yes or no.
    Rate(RateKind),
}

impl fmt::Display for MetricKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(<&'static str>::from(*self), f)
    }
}

impl From<MetricKind> for &'static str {
    fn from(kind: MetricKind) -> Self {
        match kind {
            MetricKind::Trend(kind) => kind.into(),
            MetricKind::Rate(kind) => kind.into(),
        }
    }
}

impl FromStr for MetricKind {
    type Err = UnknownName;

    /// A trend's name, or a rate's: no name is both.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse()
            .map(Self::Trend)
            .or_else(|_not_a_trend| text.parse().map(Self::Rate))
            .map_err(|_not_a_rate| UnknownName::of::<Self>(text))
    }
}

impl TextForm for MetricKind {
    const WHAT: &'static str = "metric";
}

impl TryFrom<String> for MetricKind {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<TrendKind> for MetricKind {
    fn from(kind: TrendKind) -> Self {
        Self::Trend(kind)
    }
}

impl From<RateKind> for MetricKind {
    fn from(kind: RateKind) -> Self {
        Self::Rate(kind)
    }
}

/// The name of a metric whose samples are numbers ([`TrendMetric`]). The text form is the name.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrendKind {
    /// [`DatagramMeasure::Delay`].
    #[strum(to_string = "delay_s")]
    DelayS,
    /// [`DatagramMeasure::Pdv`].
    #[strum(to_string = "pdv_s")]
    PdvS,
    /// [`DatagramMeasure::Gap`].
    #[strum(to_string = "gap_s")]
    GapS,
    /// [`TrendMetric::Reroute`].
    #[strum(to_string = "reroute_s")]
    RerouteS,
    /// [`TrendMetric::Throughput`].
    #[strum(to_string = "throughput_mbps")]
    ThroughputMbps,
    /// [`SessionMeasure::Handshake`].
    #[strum(to_string = "handshake_s")]
    HandshakeS,
    /// [`SessionMeasure::FirstByte`].
    #[strum(to_string = "ttfb_s")]
    TtfbS,
    /// [`SessionMeasure::LastByte`].
    #[strum(to_string = "ttlb_s")]
    TtlbS,
    /// [`AirtimeMeasure::Control`].
    #[strum(to_string = "control_pct")]
    ControlPct,
    /// [`AirtimeMeasure::Flood`].
    #[strum(to_string = "flood_pct")]
    FloodPct,
    /// [`AirtimeMeasure::Busy`].
    #[strum(to_string = "busy_pct")]
    BusyPct,
    /// [`TrendMetric::Formation`].
    #[strum(to_string = "formation_s")]
    FormationS,
    /// [`TrendMetric::RouteSwitch`].
    #[strum(to_string = "route_switch_s")]
    RouteSwitchS,
    /// [`TrendMetric::RouteChanges`].
    #[strum(to_string = "route_changes_per_min")]
    RouteChangesPerMin,
    /// [`TrendMetric::Peers`].
    #[strum(to_string = "peers")]
    Peers,
    /// [`TrendMetric::ChannelMhz`].
    #[strum(to_string = "channel_mhz")]
    ChannelMhz,
    /// [`TrendMetric::ChannelMove`].
    #[strum(to_string = "channel_move_s")]
    ChannelMoveS,
    /// [`TrendMetric::Frames`].
    #[strum(to_string = "frames")]
    Frames,
    /// [`TrendMetric::CategoryAirtime`].
    #[strum(to_string = "airtime_pct")]
    AirtimePct,
}

impl TextForm for TrendKind {
    const WHAT: &'static str = "metric of numbers";
}

/// The name of a metric whose samples are yes or no ([`RateMetric`]). The text form is the name.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RateKind {
    /// [`RateMetric::Delivered`].
    #[strum(to_string = "delivered")]
    Delivered,
    /// [`RateMetric::Completed`].
    #[strum(to_string = "completed")]
    Completed,
    /// [`RateMetric::Looped`].
    #[strum(to_string = "looped")]
    Looped,
    /// [`RateMetric::OnChannel`].
    #[strum(to_string = "on_channel")]
    OnChannel,
}

impl TextForm for RateKind {
    const WHAT: &'static str = "metric of yes or no";
}

/// A bound on an aggregation of a metric's samples, as k6 writes it: `p(95) < 1.5`. The
/// aggregation, `A`, is any as a scenario writes it, or one of a nature's ([`TrendAggregation`],
/// [`RateAggregation`]) once the metric is known.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Threshold<A = Aggregation> {
    aggregation: A,
    comparison: Comparison,
    bound: f64,
}

impl Threshold {
    /// The same bound, on an aggregation of a nature's, `A`.
    ///
    /// # Errors
    /// The aggregation, if it is not one of `A`'s.
    pub(crate) fn fit<A: TryFrom<Aggregation, Error = Aggregation>>(
        self,
    ) -> Result<Threshold<A>, Aggregation> {
        Ok(Threshold {
            aggregation: A::try_from(self.aggregation)?,
            comparison: self.comparison,
            bound: self.bound,
        })
    }
}

impl<A: Into<Aggregation>> Threshold<A> {
    /// The same bound, on its aggregation as a scenario writes it.
    #[must_use]
    pub(crate) fn general(self) -> Threshold {
        Threshold {
            aggregation: self.aggregation.into(),
            comparison: self.comparison,
            bound: self.bound,
        }
    }
}

impl<A: Copy> Threshold<A> {
    /// What of the samples is bounded.
    #[must_use]
    pub(crate) const fn aggregation(self) -> A {
        self.aggregation
    }

    /// How.
    #[must_use]
    pub(crate) const fn comparison(self) -> Comparison {
        self.comparison
    }

    /// By what: a finite number, in the metric's unit (a rate's from 0 to 1).
    #[must_use]
    pub const fn bound(self) -> f64 {
        self.bound
    }

    /// Whether `value`, the aggregation of a run's samples, keeps the bound.
    #[must_use]
    pub(crate) fn holds(self, value: f64) -> bool {
        match self.comparison.inequality() {
            Some(inequality) => inequality.holds(value, self.bound),
            #[expect(
                clippy::float_cmp,
                reason = "`==` is the scenario's, as k6's: meant for counts and exact values"
            )]
            None => value == self.bound,
        }
    }
}

impl<A: fmt::Display> fmt::Display for Threshold<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} {}", self.aggregation, self.comparison, self.bound)
    }
}

impl FromStr for Threshold {
    type Err = ThresholdError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || ThresholdError::Invalid(text.to_owned());
        let at = text.find(['<', '>', '=']).ok_or_else(invalid)?;
        let (aggregation, rest) = text.split_at(at);
        let operator_length = rest
            .chars()
            .take_while(|c| matches!(c, '<' | '>' | '='))
            .count();
        let (comparison, bound) = rest.split_at(operator_length);
        let aggregation: Aggregation = aggregation.trim().parse().map_err(|()| invalid())?;
        let comparison: Comparison = comparison.parse().map_err(ThresholdError::Comparison)?;
        let bound: f64 = bound.trim().parse().map_err(ThresholdError::Bound)?;
        if !bound.is_finite() {
            return Err(invalid());
        }
        Ok(Self {
            aggregation,
            comparison,
            bound,
        })
    }
}

impl TryFrom<String> for Threshold {
    type Error = ThresholdError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

/// From its text, checked as [`TryFrom<String>`] checks it: what `serde(try_from = "String")`
/// derives, which a generic type cannot.
impl<'de> serde::Deserialize<'de> for Threshold {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::try_from(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

/// A threshold that is not `<aggregation> <comparison> <number>`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ThresholdError {
    /// Not of the form at all, an unknown aggregation, or a bound that is not finite.
    #[error(
        "a threshold is <aggregation> <comparison> <finite number>, the aggregation one of avg, \
         min, max, med, p(N) with 0 < N <= 100 and at most three decimals, count and rate: \
         {0:?}"
    )]
    Invalid(String),
    /// Not one of the comparisons.
    #[error("in a threshold")]
    Comparison(#[source] UnknownName),
    /// The bound is not a number.
    #[error("a threshold's bound")]
    Bound(#[source] std::num::ParseFloatError),
}

/// What of a metric's samples a threshold bounds, or a comparison takes of each run's (ADR-173).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(try_from = "String")]
pub enum Aggregation {
    /// The mean: `avg`.
    Avg,
    /// The smallest: `min`.
    Min,
    /// The largest: `max`.
    Max,
    /// The median, `p(50)`: `med`.
    Med,
    /// A percentile, the nearest rank: `p(N)`.
    Percentile(Percentile),
    /// How many samples there are: `count`.
    Count,
    /// The share of samples that are yes: `rate`.
    Rate,
}

impl fmt::Display for Aggregation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Avg => f.write_str("avg"),
            Self::Min => f.write_str("min"),
            Self::Max => f.write_str("max"),
            Self::Med => f.write_str("med"),
            Self::Percentile(p) => write!(f, "p({p})"),
            Self::Count => f.write_str("count"),
            Self::Rate => f.write_str("rate"),
        }
    }
}

impl FromStr for Aggregation {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "avg" => Ok(Self::Avg),
            "min" => Ok(Self::Min),
            "max" => Ok(Self::Max),
            "med" => Ok(Self::Med),
            "count" => Ok(Self::Count),
            "rate" => Ok(Self::Rate),
            _ => text
                .strip_prefix("p(")
                .and_then(|rest| rest.strip_suffix(')'))
                .ok_or(())?
                .trim()
                .parse()
                .map(Self::Percentile),
        }
    }
}

impl TryFrom<String> for Aggregation {
    type Error = AggregationError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse().map_err(|()| AggregationError(text))
    }
}

/// What of numbers a threshold bounds, or a comparison takes: every aggregation but `rate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrendAggregation {
    /// The mean: `avg`.
    Avg,
    /// The smallest: `min`.
    Min,
    /// The largest: `max`.
    Max,
    /// The median, `p(50)`: `med`.
    Med,
    /// A percentile, the nearest rank: `p(N)`.
    Percentile(Percentile),
    /// How many samples there are: `count`.
    Count,
}

impl From<TrendAggregation> for Aggregation {
    fn from(aggregation: TrendAggregation) -> Self {
        match aggregation {
            TrendAggregation::Avg => Self::Avg,
            TrendAggregation::Min => Self::Min,
            TrendAggregation::Max => Self::Max,
            TrendAggregation::Med => Self::Med,
            TrendAggregation::Percentile(p) => Self::Percentile(p),
            TrendAggregation::Count => Self::Count,
        }
    }
}

impl TryFrom<Aggregation> for TrendAggregation {
    type Error = Aggregation;

    /// # Errors
    /// `rate`, which takes yes or no.
    fn try_from(aggregation: Aggregation) -> Result<Self, Self::Error> {
        match aggregation {
            Aggregation::Avg => Ok(Self::Avg),
            Aggregation::Min => Ok(Self::Min),
            Aggregation::Max => Ok(Self::Max),
            Aggregation::Med => Ok(Self::Med),
            Aggregation::Percentile(p) => Ok(Self::Percentile(p)),
            Aggregation::Count => Ok(Self::Count),
            Aggregation::Rate => Err(aggregation),
        }
    }
}

impl fmt::Display for TrendAggregation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Aggregation::from(*self).fmt(f)
    }
}

/// What of yes or no a threshold bounds, or a comparison takes: `rate` or `count`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateAggregation {
    /// The share of samples that are yes: `rate`.
    Rate,
    /// How many samples there are: `count`.
    Count,
}

impl From<RateAggregation> for Aggregation {
    fn from(aggregation: RateAggregation) -> Self {
        match aggregation {
            RateAggregation::Rate => Self::Rate,
            RateAggregation::Count => Self::Count,
        }
    }
}

impl TryFrom<Aggregation> for RateAggregation {
    type Error = Aggregation;

    /// # Errors
    /// Every aggregation of numbers but `count`.
    fn try_from(aggregation: Aggregation) -> Result<Self, Self::Error> {
        match aggregation {
            Aggregation::Rate => Ok(Self::Rate),
            Aggregation::Count => Ok(Self::Count),
            Aggregation::Avg
            | Aggregation::Min
            | Aggregation::Max
            | Aggregation::Med
            | Aggregation::Percentile(_) => Err(aggregation),
        }
    }
}

impl fmt::Display for RateAggregation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Aggregation::from(*self).fmt(f)
    }
}

/// Text that is no aggregation.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "an aggregation is one of avg, min, max, med, p(N) with 0 < N <= 100 and at most three \
     decimals, count and rate: {0:?}"
)]
pub struct AggregationError(String);

/// A percentile's N: above 0, at most 100, with at most three decimals, held exactly in
/// thousandths, so its rank is exact whatever the count of samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Percentile(u32);

/// Thousandths in one: N's decimals.
const THOUSANDTHS: u32 = 1000;
/// 100 in thousandths.
const HUNDRED: u32 = 100 * THOUSANDTHS;

impl Percentile {
    /// The median, `p(50)`, which `med` is.
    pub(crate) const MEDIAN: Self = Self(50 * THOUSANDTHS);

    /// The nearest rank of N among `n` samples, from 1: ⌈N·n/100⌉, at least 1.
    #[must_use]
    pub(crate) fn rank(self, n: usize) -> usize {
        let n = u128::try_from(n).unwrap_or(u128::MAX);
        let rank = n
            .saturating_mul(u128::from(self.0))
            .div_ceil(u128::from(HUNDRED))
            .max(1);
        usize::try_from(rank).unwrap_or(usize::MAX)
    }
}

impl FromStr for Percentile {
    type Err = ();

    /// Digits, with at most three decimals after a point: `95`, `99.9`, `0.5`.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if !digits(whole) || (text.contains('.') && !digits(fraction)) || fraction.len() > 3 {
            return Err(());
        }
        let whole: u32 = whole.parse().map_err(drop)?;
        let padded = format!("{fraction:0<3}");
        let fraction: u32 = padded.parse().map_err(drop)?;
        let thousandths = whole
            .checked_mul(THOUSANDTHS)
            .and_then(|w| w.checked_add(fraction))
            .ok_or(())?;
        (1..=HUNDRED)
            .contains(&thousandths)
            .then_some(Self(thousandths))
            .ok_or(())
    }
}

impl fmt::Display for Percentile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (whole, fraction) = (self.0 / THOUSANDTHS, self.0 % THOUSANDTHS);
        if fraction == 0 {
            write!(f, "{whole}")
        } else {
            let decimals = format!("{fraction:03}");
            write!(f, "{whole}.{}", decimals.trim_end_matches('0'))
        }
    }
}

/// How a threshold bounds its aggregation. The text form is the operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(crate) enum Comparison {
    /// Below the bound.
    #[strum(to_string = "<")]
    Below,
    /// At most the bound.
    #[strum(to_string = "<=")]
    AtMost,
    /// Above the bound.
    #[strum(to_string = ">")]
    Above,
    /// At least the bound.
    #[strum(to_string = ">=")]
    AtLeast,
    /// Exactly the bound.
    #[strum(to_string = "==")]
    Equal,
}

impl TextForm for Comparison {
    const WHAT: &'static str = "comparison";
}

impl Comparison {
    /// The inequality it is; none for `==`.
    #[must_use]
    pub(crate) const fn inequality(self) -> Option<Inequality> {
        match self {
            Self::Below => Some(Inequality::Below),
            Self::AtMost => Some(Inequality::AtMost),
            Self::Above => Some(Inequality::Above),
            Self::AtLeast => Some(Inequality::AtLeast),
            Self::Equal => None,
        }
    }
}

/// Every comparison but `==`: how a comparison's threshold bounds its statistic, as an interval
/// never equals a number (ADR-173).
#[derive(Debug, Clone, Copy, PartialEq, Eq, VariantArray)]
pub(crate) enum Inequality {
    /// Below the bound.
    Below,
    /// At most the bound.
    AtMost,
    /// Above the bound.
    Above,
    /// At least the bound.
    AtLeast,
}

impl Inequality {
    /// Whether `value` keeps `bound` by it.
    #[must_use]
    pub(crate) fn holds(self, value: f64, bound: f64) -> bool {
        match self {
            Self::Below => value < bound,
            Self::AtMost => value <= bound,
            Self::Above => value > bound,
            Self::AtLeast => value >= bound,
        }
    }
}

impl From<Inequality> for Comparison {
    fn from(inequality: Inequality) -> Self {
        match inequality {
            Inequality::Below => Self::Below,
            Inequality::AtMost => Self::AtMost,
            Inequality::Above => Self::Above,
            Inequality::AtLeast => Self::AtLeast,
        }
    }
}

/// Its comparison's operator.
impl fmt::Display for Inequality {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&Comparison::from(*self), f)
    }
}

#[cfg(test)]
mod tests;
