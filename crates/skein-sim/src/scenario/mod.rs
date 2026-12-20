// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Scenario files (08 §2.4, ADR-091, ADR-092).
//!
//! [`Scenario::load`] reads a file and checks it. A scenario is valid once loaded: every value is in range, node IDs are unique, its default size fits its nodes and
//! groups, every node's settings are `node.toml` settings the node's parser accepts, its events
//! make a possible timeline and its flows run between nodes that can carry them.
//! [`Scenario::expand`] gives the [`Run`] of a size: N nodes with their IDs, trajectories and
//! `node.toml` files, and the events and flows, which name only `[[nodes]]`.
//!
//! The parser stops at the first value that is out of range or of the wrong type, and reports it
//! at its position. The checks across values then report every problem they find, in the file's
//! order.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::config::NodeId;
use skein_common::non_empty::NonEmpty;
use skein_common::regulatory::{Band, Mounting};
use thiserror::Error;

mod events;
mod model;
mod raw;
mod report;
mod run;
mod settings;
mod traffic;
mod values;

pub use events::{
    Action, EudChange, Event, EventProblem, Link, LinkChange, LinkState, OnBands, Power,
    PowerChange, Uplink, UplinkChange,
};
pub use model::{
    Bands, Eud, EudLink, GroupCount, Igmp, Placement, Position, Propagation, Route, Trajectory,
};
pub use report::{InvalidScenario, LoadError};
pub use run::{CountError, ExpandError, ImageConfig, ImageConfigError, Origin, Run, RunNode};
pub use settings::{Settings, SettingsError};
pub use traffic::{Destination, NodeSet, Talkgroup, TalkgroupError, Traffic, TrafficProblem};
pub use values::{
    Height, Meters, NodeCount, NodeCountError, PathLossExponent, Point, RealError, ScenarioName,
    ScenarioNameError, Seed, Shadowing, Spacing, Speed,
};

/// A valid scenario: what to simulate, for how long, at which size by default.
#[derive(Debug, Clone)]
pub struct Scenario {
    name: ScenarioName,
    duration: Duration,
    seed: Seed,
    bands: Bands,
    settings: Settings,
    nodes: BTreeMap<NodeId, NodeSpec>,
    size: Size,
    events: Vec<Event>,
    traffic: Vec<Traffic>,
}

/// A node with a fixed ID (`[[nodes]]`).
#[derive(Debug, Clone)]
struct NodeSpec {
    trajectory: Trajectory,
    eud: Option<Eud>,
    settings: Settings,
}

/// Nodes placed by a pattern (`[[groups]]`).
#[derive(Debug, Clone)]
struct Group {
    count: GroupCount,
    placement: Placement,
    eud: Option<Eud>,
    settings: Settings,
}

/// How big a run is.
#[derive(Debug, Clone)]
enum Size {
    /// The `[[nodes]]` alone: `count` of them.
    Fixed { count: NodeCount },
    /// The `[[nodes]]` and the groups, `default` nodes unless a run asks for another count.
    Groups {
        groups: NonEmpty<Group>,
        default: NodeCount,
    },
}

/// Why a scenario text is not a valid scenario.
#[derive(Debug, Error)]
pub enum ScenarioError {
    /// A syntax error, an unknown key, or a value of the wrong type or out of range.
    #[error("not a scenario file: {}", .0.message())]
    Toml(#[source] toml::de::Error),
    /// The values do not fit together; every problem found.
    #[error("{} problem(s) in the scenario", .0.len())]
    Invalid(NonEmpty<Problem>),
}

impl ScenarioError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Toml(_) => "scenario-toml-invalid",
            Self::Invalid(_) => "scenario-invalid",
        }
    }
}

/// Something about values that do not fit together, and where.
#[derive(Debug, Error)]
#[error("{kind}")]
pub struct Problem {
    span: Option<Range<usize>>,
    #[source]
    kind: ProblemKind,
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
    pub fn span(&self) -> Option<Range<usize>> {
        self.span.clone()
    }

    /// What it is.
    #[must_use]
    pub const fn kind(&self) -> &ProblemKind {
        &self.kind
    }
}

/// What is wrong.
#[derive(Debug, Error)]
pub enum ProblemKind {
    /// Neither `[[nodes]]` nor `[[groups]]`.
    #[error("the scenario has no nodes: add [[nodes]] or [[groups]]")]
    NoNodes,
    /// Two `[[nodes]]` with one ID.
    #[error("node ID {0} is used twice")]
    DuplicateNodeId(NodeId),
    /// `node_count` without groups: only groups change with the size.
    #[error("node_count needs [[groups]]: without them a run has exactly the [[nodes]]")]
    NodeCountWithoutGroups,
    /// Groups without `node_count`: a run needs a default size.
    #[error("[[groups]] need node_count, the size of a run by default")]
    GroupsWithoutNodeCount,
    /// `node_count` does not fit the nodes and groups.
    #[error("node_count does not fit the nodes and groups")]
    NodeCountDoesNotFit(#[source] CountError),
    /// An event that cannot happen where and when the scenario puts it.
    #[error(transparent)]
    Event(EventProblem),
    /// A flow that cannot run as the scenario has it.
    #[error(transparent)]
    Traffic(TrafficProblem),
    /// A route file that cannot be read.
    #[error("route file {}", .file.display())]
    RouteFile {
        /// The file, resolved against the scenario's directory.
        file: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
}

impl ProblemKind {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::NoNodes => "no-nodes",
            Self::DuplicateNodeId(_) => "duplicate-node-id",
            Self::NodeCountWithoutGroups => "node-count-without-groups",
            Self::GroupsWithoutNodeCount => "groups-without-node-count",
            Self::NodeCountDoesNotFit(_) => "node-count-does-not-fit",
            Self::Event(problem) => problem.kind(),
            Self::Traffic(problem) => problem.kind(),
            Self::RouteFile { .. } => "route-file-unreadable",
        }
    }
}

impl Scenario {
    /// Reads and checks the scenario file at `path`, route files included: they must exist.
    ///
    /// # Errors
    /// [`LoadError`] when the file cannot be read or is not a valid scenario, or a route file
    /// cannot be read.
    pub fn load(path: &Path) -> Result<Self, LoadError> {
        let text = fs::read_to_string(path).map_err(|source| LoadError::Read {
            path: path.to_owned(),
            source,
        })?;
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        let checked = Self::parse(&text, dir).and_then(|parsed| {
            let problems = parsed
                .routes
                .into_iter()
                .filter_map(RouteRef::check)
                .collect();
            NonEmpty::try_from_vec(problems)
                .ok()
                .map_or(Ok(parsed.scenario), |p| Err(ScenarioError::Invalid(p)))
        });
        checked.map_err(|error| LoadError::invalid(path, text, error))
    }

    /// Checks a scenario's text. Route files are resolved against `dir`, the scenario's directory;
    /// [`Self::load`] checks that they exist.
    ///
    /// # Errors
    /// [`ScenarioError`] when the text is not a valid scenario.
    fn parse(text: &str, dir: &Path) -> Result<Parsed, ScenarioError> {
        let raw: raw::Scenario = toml::from_str(text).map_err(ScenarioError::Toml)?;
        let mut problems = Vec::new();
        let (nodes, routes) = explicit_nodes(raw.nodes, dir, &mut problems);
        let duration: Duration = raw.duration_s.into();
        let capabilities = capabilities(&raw.settings, &nodes);
        let events = timeline(raw.events, duration, &capabilities, &mut problems);
        let (traffic, traffic_problems) = traffic::check_traffic(
            raw.traffic
                .into_iter()
                .map(|t| (t.span(), t.into_inner()))
                .collect(),
            &capabilities,
        );
        problems.extend(
            traffic_problems
                .into_iter()
                .map(|(span, p)| Problem::at(span, ProblemKind::Traffic(p))),
        );
        let size = size(&nodes, raw.groups, raw.node_count).map_err(|p| problems.push(p));
        if let Ok(problems) = NonEmpty::try_from_vec(in_file_order(problems)) {
            return Err(ScenarioError::Invalid(problems));
        }
        let Ok(size) = size else {
            unreachable!("a size problem was pushed among the problems, which are none");
        };
        let propagation = |band, raw: Option<raw::Propagation>| {
            raw.map_or(Propagation::placeholder(band), |p| {
                Propagation::with(band, p.model, p.pathloss_exponent, p.shadowing_db)
            })
        };
        let scenario = Self {
            name: raw.name,
            duration,
            seed: raw.seed,
            bands: Bands::new(
                propagation(Band::Mesh24, raw.bands.mesh24),
                propagation(Band::Mesh5, raw.bands.mesh5),
            ),
            settings: raw.settings,
            nodes,
            size,
            events,
            traffic,
        };
        Ok(Parsed { scenario, routes })
    }

    /// The scenario's name.
    #[must_use]
    pub const fn name(&self) -> &ScenarioName {
        &self.name
    }

    /// How long a run lasts.
    #[must_use]
    pub const fn duration(&self) -> Duration {
        self.duration
    }

    /// The seed of every random choice of a run.
    #[must_use]
    pub const fn seed(&self) -> Seed {
        self.seed
    }

    /// Each band's propagation.
    #[must_use]
    pub const fn bands(&self) -> &Bands {
        &self.bands
    }

    /// The size of a run that asks for none: `node_count`, or the `[[nodes]]` of a scenario
    /// without groups.
    #[must_use]
    pub const fn default_size(&self) -> NodeCount {
        match &self.size {
            Size::Groups { default, .. } => *default,
            Size::Fixed { count } => *count,
        }
    }

    /// The events, in time order (file order within a time).
    #[must_use]
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// The flows.
    #[must_use]
    pub fn traffic(&self) -> &[Traffic] {
        &self.traffic
    }

    /// Whether a run can ask for another size: the scenario has groups.
    #[must_use]
    pub const fn is_scalable(&self) -> bool {
        matches!(self.size, Size::Groups { .. })
    }
}

/// `problems` in the order of their positions in the file; problems without one first.
fn in_file_order(mut problems: Vec<Problem>) -> Vec<Problem> {
    problems.sort_by_key(|p| p.span.as_ref().map(|span| span.start));
    problems
}

/// What each `[[nodes]]` entry can do, from its settings merged over the scenario's.
fn capabilities(
    scenario: &Settings,
    nodes: &BTreeMap<NodeId, NodeSpec>,
) -> BTreeMap<NodeId, events::Capabilities> {
    nodes
        .iter()
        .map(|(&id, spec)| {
            let settings = scenario.merged(&spec.settings);
            let capabilities = events::Capabilities {
                gateway: settings.is_gateway(),
                ground: settings.mounting() == Some(Mounting::Ground),
                eud: spec.eud.map(|eud| eud.link),
            };
            (id, capabilities)
        })
        .collect()
}

/// The events in time order (file order within a time), checked as a timeline.
fn timeline(
    raw: Vec<toml::Spanned<events::RawEvent>>,
    end: Duration,
    nodes: &BTreeMap<NodeId, events::Capabilities>,
    problems: &mut Vec<Problem>,
) -> Vec<Event> {
    let mut events = Vec::new();
    for raw in raw {
        let span = raw.span();
        match Event::try_from(raw.into_inner()) {
            Ok(event) => events.push((span, event)),
            Err(events::SameNodeTwice(node)) => problems.push(Problem::at(
                span,
                ProblemKind::Event(EventProblem::LinkToItself(node)),
            )),
        }
    }
    // A stable sort keeps the file's order among events at the same time.
    events.sort_by_key(|(_, event)| event.at);
    for (span, problem) in events::check_timeline(&events, end, nodes) {
        problems.push(Problem::at(span, ProblemKind::Event(problem)));
    }
    events.into_iter().map(|(_, event)| event).collect()
}

/// A parsed scenario and the route files [`Scenario::load`] checks.
struct Parsed {
    scenario: Scenario,
    routes: Vec<RouteRef>,
}

/// A route file a scenario names, and where.
#[derive(Debug)]
struct RouteRef {
    span: Range<usize>,
    file: PathBuf,
}

impl RouteRef {
    /// The problem, if the file is not a readable regular file.
    fn check(self) -> Option<Problem> {
        let result = fs::metadata(&self.file).and_then(|meta| {
            if meta.is_file() {
                Ok(())
            } else {
                Err(io::Error::other("not a regular file"))
            }
        });
        result.err().map(|source| {
            Problem::at(
                self.span,
                ProblemKind::RouteFile {
                    file: self.file,
                    source,
                },
            )
        })
    }
}

/// The `[[nodes]]` by ID, and their route files. A node ID used again is a problem; its node is
/// left out.
fn explicit_nodes(
    raw: Vec<raw::Node>,
    dir: &Path,
    problems: &mut Vec<Problem>,
) -> (BTreeMap<NodeId, NodeSpec>, Vec<RouteRef>) {
    let mut nodes = BTreeMap::new();
    let mut routes = Vec::new();
    for node in raw {
        let id = *node.id.get_ref();
        if nodes.contains_key(&id) {
            problems.push(Problem::at(
                node.id.span(),
                ProblemKind::DuplicateNodeId(id),
            ));
            continue;
        }
        let span = node.trajectory.span();
        let trajectory = match node.trajectory.into_inner() {
            raw::Trajectory::Static { pos, height_m } => Trajectory::Static(Position {
                point: pos,
                height: height_m,
            }),
            raw::Trajectory::Route {
                file,
                speed_kmh,
                offset_s,
            } => {
                let file = dir.join(file);
                routes.push(RouteRef {
                    span,
                    file: file.clone(),
                });
                Trajectory::Route(Route::new(file, speed_kmh, offset_s.into()))
            }
        };
        let spec = NodeSpec {
            trajectory,
            eud: node.eud,
            settings: node.settings,
        };
        nodes.insert(id, spec);
    }
    (nodes, routes)
}

/// The size of the scenario's runs, from its nodes, groups and `node_count`.
fn size(
    nodes: &BTreeMap<NodeId, NodeSpec>,
    groups: Vec<toml::Spanned<raw::Group>>,
    node_count: Option<toml::Spanned<NodeCount>>,
) -> Result<Size, Problem> {
    let first_group = groups.first().map(toml::Spanned::span);
    let groups = NonEmpty::try_from_vec(
        groups
            .into_iter()
            .map(|g| {
                let g = g.into_inner();
                Group {
                    count: g.count,
                    placement: g.placement,
                    eud: g.eud,
                    settings: g.settings,
                }
            })
            .collect(),
    )
    .ok();
    match (groups, node_count) {
        (None, None) => NodeCount::of_len(nodes.len())
            .map(|count| Size::Fixed { count })
            .ok_or(Problem {
                span: None,
                kind: ProblemKind::NoNodes,
            }),
        (None, Some(count)) => Err(Problem::at(
            count.span(),
            ProblemKind::NodeCountWithoutGroups,
        )),
        (Some(_), None) => Err(Problem {
            span: first_group,
            kind: ProblemKind::GroupsWithoutNodeCount,
        }),
        (Some(groups), Some(count)) => {
            let span = count.span();
            let default = count.into_inner();
            run::member_counts(nodes.len(), &groups, default)
                .map(|_| Size::Groups { groups, default })
                .map_err(|e| Problem::at(span, ProblemKind::NodeCountDoesNotFit(e)))
        }
    }
}

impl fmt::Display for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} nodes by default, {} s, seed {}",
            self.name,
            self.default_size(),
            self.duration.as_secs_f64(),
            self.seed
        )
    }
}

#[cfg(test)]
mod tests;
