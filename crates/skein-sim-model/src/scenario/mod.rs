// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Scenario files (08 §2.4, ADR-091, ADR-092).
//!
//! [`Scenario::load`] reads a file and checks it. A scenario is valid once loaded: every value is in
//! range, node IDs are unique, its default size fits its nodes and groups, every node's settings
//! are `node.toml` settings the node's parser accepts, its events make a possible timeline, its
//! flows run between nodes that can carry them, and its routes are read and placed in its local
//! frame (ADR-103); its placements keep every member any run can have within the frame; and the
//! random waypoints of its default run stay within the trip limit (ADR-104). It keeps its text and
//! its route files' as they were read ([`Scenario::source`], [`Scenario::routes`]), which a run's
//! directory holds (08 §2.6).
//! [`Scenario::default_run`] gives the [`Run`] of its default size, [`Scenario::run_of`] that of
//! another size: N nodes with their IDs, trajectories and `node.toml` files, and the events, flows
//! and asserts, whose targets name `[[nodes]]` and the members of named groups (ADR-195): each run
//! resolves them against its own members and checks them, the default run's when the scenario
//! loads. [`Scenario::run_of_size`] gives the run of a size asked for or not,
//! [`Scenario::recorded_run`] that of the size a run's directory records.
//!
//! The parser stops at the first value that is out of range or of the wrong type, and reports it
//! at its position. The checks across values then report every problem they find, in the file's
//! order.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::path::PathBuf;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::non_empty::NonEmpty;
use skein_common::settings::NodeToml;
use thiserror::Error;

use crate::ids::Seed;
use crate::mobility::{RouteError, TooManyTrips, Track};
use crate::propagation::Bands;

mod asserts;
mod events;
mod load;
mod model;
mod raw;
mod report;
mod run;
mod script;
mod settings;
mod targets;
mod traffic;
mod values;

pub(crate) use asserts::check::{AssertProblem, NatureKind, Selection};
pub use asserts::{
    Aggregation, AggregationError, AirtimeMeasure, Assert, AssertName, AssertNameError,
    DatagramMeasure, Interfaces, MetricKind, MetricRef, OfCategory, Pairs, Percentile,
    RateAggregation, RateKind, RateMetric, Routes, SessionMeasure, SwitchCause, Threshold,
    ThresholdError, TrendAggregation, TrendKind, TrendMetric,
};
pub(crate) use asserts::{Bounded, Comparison, Inequality};
pub(crate) use events::check::EventProblem;
pub use events::{
    Acted, Action, EudChange, Event, EventKind, JamLength, LinkChange, LinkChangeKind, OnBands,
    Played, PlayedError, PowerChange, Timeline, UplinkChange,
};
pub use model::{Eud, EudLink, Igmp};
pub(crate) use model::{GroupCount, Mobility, Placement, Trajectory};
pub(crate) use report::line_column;
pub use report::{InvalidScenario, LoadError};
pub use run::{CountError, ImageConfig, ImageConfigError, RebuildError, Run, RunNode, SizeError};
use script::Script;
pub use script::{Table, TableError, TableKind};
use settings::NodeSettings;
pub(crate) use settings::SettingsError;
use targets::{GroupName, TargetProblem};
use traffic::check::Gateways;
pub(crate) use traffic::check::TrafficProblem;
pub use traffic::draws::{RtpStart, report_phase, rtp_start};
pub use traffic::{
    BulkLoad, Directed, Flow, FlowWindow, Measure, NodeSet, PROBE_INTERVAL, PttTiming, Reports,
    Sessions, TlsSessions, Traffic,
};
pub use values::{
    DATAGRAM_HEADER_BYTES, DATAGRAM_MAX_BYTES, DatagramSize, DatagramSizeError, FlowName,
    FlowNameError, NodeCount, NodeCountError, PROBE_SIZE, ResponseSize, ResponseSizeError,
    RouteFile, RouteFileError, ScenarioName, ScenarioNameError, Talkgroup, TalkgroupError,
    TrafficKind,
};
pub(crate) use values::{NAME_MAX_BYTES, Names, default_name, is_word_list};

/// A valid scenario: what to simulate, for how long, at which size by default.
#[derive(Debug, Clone)]
pub struct Scenario {
    spec: Spec,
    /// The run of its default size, made once when it loaded: it cannot fail then.
    default: Run,
    /// The text it was parsed from.
    source: String,
    /// The text of each route file it names, as read; the routes of `spec`'s nodes hold their
    /// points.
    routes: BTreeMap<RouteFile, String>,
}

/// What every run of a scenario is made of.
#[derive(Debug, Clone)]
struct Spec {
    name: ScenarioName,
    duration: Duration,
    seed: Seed,
    bands: Bands,
    nodes: BTreeMap<NodeId, NodeSpec>,
    size: Size,
    /// The `[[events]]`, `[[traffic]]` and `[[assert]]` tables as written: each run resolves their
    /// targets (ADR-195).
    script: Script,
    /// Whether every run has a gateway, which flows to the internet need.
    gateways: Gateways,
}

/// A node with a fixed ID (`[[nodes]]`), with its track, the same in every run, and the
/// `node.toml` of its settings.
#[derive(Debug, Clone)]
struct NodeSpec {
    trajectory: Trajectory,
    track: Track,
    eud: Option<Eud>,
    node_toml: NodeToml,
}

/// Nodes placed by a pattern (`[[groups]]`): a placement that keeps every member any run can have
/// within the frame (`load::placement_fits`), how they move from there, and their settings; a name,
/// if tables name its members (ADR-195).
#[derive(Debug, Clone)]
struct Group {
    name: Option<GroupName>,
    count: GroupCount,
    placement: Placement,
    mobility: Option<Mobility>,
    eud: Option<Eud>,
    settings: NodeSettings,
}

/// How big a run is.
#[derive(Debug, Clone)]
enum Size {
    /// The `[[nodes]]` alone: `count` of them.
    Fixed { count: NodeCount },
    /// The `[[nodes]]` and the groups, `default` nodes unless a run asks for another count; each
    /// group with its members in a run of `default` nodes.
    Groups {
        groups: NonEmpty<(Group, usize)>,
        default: NodeCount,
    },
}

/// Why a scenario text is not a valid scenario.
#[derive(Debug, Error)]
pub(crate) enum ScenarioError {
    /// A syntax error, an unknown key, or a value of the wrong type or out of range.
    #[error("not a scenario file")]
    Toml(#[source] toml::de::Error),
    /// The values do not fit together; every problem found.
    #[error("{} problem(s) in the scenario", .0.len())]
    Invalid(NonEmpty<Problem>),
}

impl ScenarioError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Toml(_) => "scenario-toml-invalid",
            Self::Invalid(_) => "scenario-invalid",
        }
    }
}

/// Something about values that do not fit together, and where. It reads as its [`ProblemKind`],
/// whose causes are its own.
#[derive(Debug)]
pub(crate) struct Problem {
    span: Option<Range<usize>>,
    kind: ProblemKind,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.kind, f)
    }
}

impl std::error::Error for Problem {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.kind.source()
    }
}

impl Problem {
    const fn at(span: Range<usize>, kind: ProblemKind) -> Self {
        Self {
            span: Some(span),
            kind,
        }
    }

    /// Where in the scenario text, as a byte range, when it is about one place.
    #[must_use]
    pub(crate) fn span(&self) -> Option<Range<usize>> {
        self.span.clone()
    }

    /// What it is, which the tests compare.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &ProblemKind {
        &self.kind
    }
}

/// What is wrong.
#[derive(Debug, Error)]
pub(crate) enum ProblemKind {
    /// Neither `[[nodes]]` nor `[[groups]]`.
    #[error("the scenario has no nodes: add [[nodes]] or [[groups]]")]
    NoNodes,
    /// Two `[[nodes]]` with one ID.
    #[error("node ID {0} is used twice")]
    DuplicateNodeId(NodeId),
    /// Two `[[groups]]` with one name.
    #[error("group name {0} is used twice")]
    DuplicateGroupName(GroupName),
    /// `node_count` without groups: only groups change with the size.
    #[error("node_count needs [[groups]]: without them a run has exactly the [[nodes]]")]
    NodeCountWithoutGroups,
    /// Groups without `node_count`: a run needs a default size.
    #[error("[[groups]] need node_count, the size of a run by default")]
    GroupsWithoutNodeCount,
    /// `node_count` does not fit the nodes and groups.
    #[error("node_count does not fit the nodes and groups")]
    NodeCountDoesNotFit(#[source] CountError),
    /// A table's target that names no node of the default run (ADR-195).
    #[error(transparent)]
    Target(TargetProblem),
    /// An event that cannot happen where and when the scenario puts it.
    #[error(transparent)]
    Event(EventProblem),
    /// A flow that cannot run as the scenario has it.
    #[error(transparent)]
    Traffic(TrafficProblem),
    /// An assert that cannot be judged as the scenario has it.
    #[error(transparent)]
    Assert(AssertProblem),
    /// A route file that is not a route.
    #[error("route file {}", .file.display())]
    RouteFile {
        /// The file, resolved against the scenario's directory.
        file: PathBuf,
        /// Why.
        #[source]
        source: RouteError,
    },
    /// A route in a scenario without `geo_origin`.
    #[error("a route needs geo_origin, the place of the scenario's (0, 0) on the map")]
    RouteWithoutGeoOrigin,
    /// A node's or group's settings do not make a `node.toml` with the scenario's.
    #[error("its settings, merged with the scenario's")]
    Settings(#[source] SettingsError),
    /// A group's placement puts a member that a run can have beyond any finite coordinate.
    #[error("the placement puts members beyond any finite coordinate")]
    PlacementOutOfFrame,
    /// A node's random waypoint, alone or as a member of a group in the default run, needs more
    /// trips than the limit (ADR-104).
    #[error("node {node}")]
    TooManyTrips {
        /// The node.
        node: NodeId,
        /// Why.
        #[source]
        source: TooManyTrips,
    },
}

impl ProblemKind {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NoNodes => "no-nodes",
            Self::DuplicateNodeId(_) => "duplicate-node-id",
            Self::DuplicateGroupName(_) => "duplicate-group-name",
            Self::NodeCountWithoutGroups => "node-count-without-groups",
            Self::GroupsWithoutNodeCount => "groups-without-node-count",
            Self::NodeCountDoesNotFit(_) => "node-count-does-not-fit",
            Self::Target(problem) => problem.kind(),
            Self::Event(problem) => problem.kind(),
            Self::Traffic(problem) => problem.kind(),
            Self::Assert(problem) => problem.kind(),
            Self::RouteFile { source, .. } => source.kind(),
            Self::RouteWithoutGeoOrigin => "route-without-geo-origin",
            Self::Settings(error) => error.kind(),
            Self::PlacementOutOfFrame => "placement-out-of-frame",
            Self::TooManyTrips { .. } => "too-many-trips",
        }
    }
}

impl Scenario {
    /// The scenario's name.
    #[must_use]
    pub const fn name(&self) -> &ScenarioName {
        &self.spec.name
    }

    /// How long a run lasts.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn duration(&self) -> Duration {
        self.spec.duration
    }

    /// The seed of every random choice of a run.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn seed(&self) -> Seed {
        self.spec.seed
    }

    /// Each band's propagation.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn bands(&self) -> &Bands {
        &self.spec.bands
    }

    /// The size of a run that asks for none: `node_count`, or the `[[nodes]]` of a scenario
    /// without groups.
    #[must_use]
    pub const fn default_size(&self) -> NodeCount {
        match &self.spec.size {
            Size::Groups { default, .. } => *default,
            Size::Fixed { count } => *count,
        }
    }

    /// The default run's events, in time order (file order within a time).
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn events(&self) -> &Timeline {
        self.default.events()
    }

    /// The default run's flows, in file order.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn traffic(&self) -> &[Flow] {
        self.default.traffic()
    }

    /// Whether a run can ask for another size: the scenario has groups.
    #[must_use]
    pub const fn is_scalable(&self) -> bool {
        matches!(self.spec.size, Size::Groups { .. })
    }

    /// The text it was parsed from, byte for byte: the scenario as run, whatever its file holds
    /// now.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The route files it names, each once, in path order: its path within the scenario's
    /// directory, and its text as it was read.
    pub fn routes(&self) -> impl Iterator<Item = (&RouteFile, &str)> {
        self.routes.iter().map(|(file, text)| (file, text.as_str()))
    }
}

impl fmt::Display for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} nodes by default, {} s, seed {}",
            self.spec.name,
            self.default_size(),
            self.spec.duration.as_secs_f64(),
            self.spec.seed
        )
    }
}

#[cfg(test)]
mod tests;
