// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Scenario files (08 §2.4, ADR-091, ADR-092).
//!
//! [`Scenario::load`] reads a file and checks it. A scenario is valid once loaded: every value is in
//! range, node IDs are unique, its default size fits its nodes and groups, every node's settings
//! are `node.toml` settings the node's parser accepts, its events make a possible timeline, its
//! flows run between nodes that can carry them, and its routes are read and placed in its local
//! frame (ADR-103); its placements keep every member any run can have within the frame; and the
//! random waypoints of its default run stay within the trip limit (ADR-104).
//! [`Scenario::default_run`] gives the [`Run`] of its default size, [`Scenario::run_of`] that of
//! another size: N nodes with their IDs, trajectories and `node.toml` files, and the events and
//! flows, which name only `[[nodes]]`.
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

use skein_common::config::{NodeId, NodeToml};
use skein_common::non_empty::{NonEmpty, both};
use skein_common::regulatory::Band;
use thiserror::Error;

use crate::mobility::{GeoLine, LocalFrame, RouteError, RoutePath, TooManyTrips, Track};

mod events;
mod model;
mod raw;
mod report;
mod run;
mod settings;
mod traffic;
mod values;

pub(crate) use events::{
    Action, EudChange, EventKind, EventProblem, JamLength, Link, LinkChange, OnBands, PowerChange,
    Uplink,
};
pub use events::{Event, Timeline};
pub(crate) use model::{Bands, Eud, EudLink, GroupCount, Mobility, Placement, Propagation};
pub use model::{Position, RandomWaypoint, Route, Trajectory};
pub use report::{InvalidScenario, LoadError};
pub use run::{CountError, ImageConfig, ImageConfigError, Origin, Run, RunNode, SizeError};
use settings::NodeSettings;
pub(crate) use settings::{Settings, SettingsError};
pub(crate) use traffic::{
    BulkLoad, DATAGRAM_HEADER_BYTES, PROBE_INTERVAL, PROBE_SIZE, TlsSessions, Traffic, TrafficKind,
    TrafficProblem,
};
pub use traffic::{Flow, FlowName, FlowNameError};
#[cfg(test)]
pub(crate) use values::PositiveSeconds;
pub(crate) use values::lerp;
pub use values::{
    Area, Attenuation, AttenuationError, Distance, Height, Interval, IntervalError, NodeCount,
    NodeCountError, RealError, ScenarioName, ScenarioNameError, Seed, Speed,
};
pub(crate) use values::{Latitude, Longitude, Meters, PathLossExponent, Point, Rate};

/// A valid scenario: what to simulate, for how long, at which size by default.
#[derive(Debug, Clone)]
pub struct Scenario {
    name: ScenarioName,
    duration: Duration,
    seed: Seed,
    bands: Bands,
    nodes: BTreeMap<NodeId, NodeSpec>,
    size: Size,
    events: Timeline,
    traffic: Vec<Flow>,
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
/// within the frame (`placement_fits`), how they move from there, and their settings.
#[derive(Debug, Clone)]
struct Group {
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

    /// What it is.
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
            Self::NodeCountWithoutGroups => "node-count-without-groups",
            Self::GroupsWithoutNodeCount => "groups-without-node-count",
            Self::NodeCountDoesNotFit(_) => "node-count-does-not-fit",
            Self::Event(problem) => problem.kind(),
            Self::Traffic(problem) => problem.kind(),
            Self::RouteFile { source, .. } => source.kind(),
            Self::RouteWithoutGeoOrigin => "route-without-geo-origin",
            Self::Settings(error) => error.kind(),
            Self::PlacementOutOfFrame => "placement-out-of-frame",
            Self::TooManyTrips { .. } => "too-many-trips",
        }
    }
}

impl Scenario {
    /// Reads and checks the scenario file at `path`, and the route files it names.
    ///
    /// # Errors
    /// [`LoadError`] when the file cannot be read or is not a valid scenario; a route file that
    /// is not a route makes the scenario invalid.
    pub fn load(path: &Path) -> Result<Self, LoadError> {
        let text = fs::read_to_string(path).map_err(|source| LoadError::Read {
            path: path.to_owned(),
            source,
        })?;
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        Self::parse(&text, dir, &mut |file| fs::read_to_string(file))
            .map_err(|error| LoadError::invalid(path, text, error))
    }

    /// Checks a scenario's text. Route files are resolved against `dir`, the scenario's directory,
    /// and read with `read`.
    ///
    /// # Errors
    /// [`ScenarioError`] when the text is not a valid scenario.
    fn parse(
        text: &str,
        dir: &Path,
        read: &mut impl FnMut(&Path) -> io::Result<String>,
    ) -> Result<Self, ScenarioError> {
        let raw: raw::Scenario = toml::from_str(text).map_err(ScenarioError::Toml)?;
        let mut problems = Vec::new();
        let frame = raw.geo_origin.map(LocalFrame::new);
        let duration: Duration = raw.duration_s.into();
        let nodes = explicit_nodes(
            raw.nodes,
            &raw.settings,
            Context {
                dir,
                frame: frame.as_ref(),
                seed: raw.seed,
                duration,
            },
            read,
            &mut problems,
        );
        let capabilities = capabilities(&nodes);
        let events = timeline(raw.events, duration, &capabilities, &mut problems);
        let groups = groups(raw.groups, &raw.settings, &mut problems);
        let group_spans: Vec<Range<usize>> = groups.iter().map(toml::Spanned::span).collect();
        let gateways = gateways(&capabilities, &groups);
        let (traffic, traffic_problems) = traffic::check_traffic(
            raw.traffic
                .into_iter()
                .map(|t| (t.span(), t.into_inner()))
                .collect(),
            &capabilities,
            gateways,
            duration,
        );
        problems.extend(
            traffic_problems
                .into_iter()
                .map(|(span, p)| Problem::at(span, ProblemKind::Traffic(p))),
        );
        let size = size(nodes.len(), groups, raw.node_count);
        let others = NonEmpty::try_from_vec(problems).map_or(Ok(()), Err);
        let ((), size) = both(others, size)
            .map_err(|problems| ScenarioError::Invalid(in_file_order(problems)))?;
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
            nodes,
            size,
            events,
            traffic,
        };
        // The default run cannot fail (`default_run`): its group members' walks are within the
        // trip limit, checked here once. `[[nodes]]` were checked with their tracks.
        match scenario.walk_default_run() {
            Ok(_) => Ok(scenario),
            Err(walk) => {
                let span = group_spans.get(walk.group.get().saturating_sub(1)).cloned();
                let kind = ProblemKind::TooManyTrips {
                    node: walk.node,
                    source: walk.source,
                };
                Err(ScenarioError::Invalid(NonEmpty::new(Problem {
                    span,
                    kind,
                })))
            }
        }
    }

    /// The scenario's name.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn name(&self) -> &ScenarioName {
        &self.name
    }

    /// How long a run lasts.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn duration(&self) -> Duration {
        self.duration
    }

    /// The seed of every random choice of a run.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn seed(&self) -> Seed {
        self.seed
    }

    /// Each band's propagation.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn bands(&self) -> &Bands {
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
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn events(&self) -> &Timeline {
        &self.events
    }

    /// The flows, in file order.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn traffic(&self) -> &[Flow] {
        &self.traffic
    }

    /// Whether a run can ask for another size: the scenario has groups.
    #[must_use]
    pub const fn is_scalable(&self) -> bool {
        matches!(self.size, Size::Groups { .. })
    }
}

/// `problems` in the order of their positions in the file; problems without one first.
fn in_file_order(mut problems: NonEmpty<Problem>) -> NonEmpty<Problem> {
    // A stable sort keeps the order of the checks among problems at one place.
    problems.sort_by_key(|p| p.span.as_ref().map(|span| span.start));
    problems
}

/// What each `[[nodes]]` entry can do, from its `node.toml`.
fn capabilities(nodes: &BTreeMap<NodeId, NodeSpec>) -> BTreeMap<NodeId, events::Capabilities> {
    nodes
        .iter()
        .map(|(&id, spec)| {
            let capabilities = events::Capabilities {
                uplink: settings::uplink_enabled(&spec.node_toml).then_some(Uplink::Up),
                mounting: spec.node_toml.mounting(),
                eud: spec.eud.map(|eud| eud.link),
            };
            (id, capabilities)
        })
        .collect()
}

/// Whether every run has a gateway: a `[[nodes]]` entry, or a member of a group of a fixed count.
/// A group that takes a share of the rest may have no member in a run.
fn gateways(
    nodes: &BTreeMap<NodeId, events::Capabilities>,
    groups: &[toml::Spanned<Group>],
) -> traffic::Gateways {
    let explicit = nodes.values().any(|c| c.uplink.is_some());
    let fixed_group = groups
        .iter()
        .map(toml::Spanned::get_ref)
        .any(|g| match g.count {
            GroupCount::Exactly(_) => g.settings.is_gateway(),
            GroupCount::Rest => false,
        });
    if explicit || fixed_group {
        traffic::Gateways::InEveryRun
    } else {
        traffic::Gateways::NotInEveryRun
    }
}

/// The events, read against the `[[nodes]]`, in time order (file order within a time), checked as
/// a timeline.
fn timeline(
    raw: Vec<toml::Spanned<events::RawEvent>>,
    end: Duration,
    nodes: &BTreeMap<NodeId, events::Capabilities>,
    problems: &mut Vec<Problem>,
) -> Timeline {
    let mut events = Vec::new();
    for raw in raw {
        let span = raw.span();
        match Event::read(raw.into_inner(), nodes) {
            Ok(event) => events.push((span, event)),
            Err(problem) => problems.push(Problem::at(span, ProblemKind::Event(problem))),
        }
    }
    let events = events::Sorted::new(events);
    for (span, problem) in events::check_timeline(&events, end, nodes) {
        problems.push(Problem::at(span, ProblemKind::Event(problem)));
    }
    events.into()
}

/// What the `[[nodes]]` need of the scenario for their tracks.
#[derive(Debug, Clone, Copy)]
struct Context<'a> {
    /// The scenario's directory, which route files are resolved against.
    dir: &'a Path,
    /// The local frame, if the scenario has a `geo_origin`.
    frame: Option<&'a LocalFrame>,
    /// The run's seed, of random waypoints.
    seed: Seed,
    /// The run's duration, until which tracks go.
    duration: Duration,
}

/// The `[[nodes]]` by ID, with their routes read and placed in the frame, their tracks, and their
/// `node.toml` from their settings over `scenario`'s. A node ID used again is a problem; its node is
/// left out.
fn explicit_nodes(
    raw: Vec<raw::Node>,
    scenario: &Settings,
    context: Context<'_>,
    read: &mut impl FnMut(&Path) -> io::Result<String>,
    problems: &mut Vec<Problem>,
) -> BTreeMap<NodeId, NodeSpec> {
    let mut nodes = BTreeMap::new();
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
        let trajectory = trajectory(node.trajectory.into_inner(), &span, context, read, problems);
        let track = trajectory
            .track(id, context.seed, context.duration)
            .unwrap_or_else(|source| {
                problems.push(Problem::at(
                    span,
                    ProblemKind::TooManyTrips { node: id, source },
                ));
                // Never leaves `parse`: a problem was pushed, so the scenario is invalid.
                Track::still(Position {
                    point: Point::ORIGIN,
                    height: Height::constant(0.0),
                })
            });
        let node_toml = match NodeSettings::merge(scenario, &node.settings) {
            Ok(settings) => settings.node_toml(id),
            Err(error) => {
                problems.push(Problem::at(node.id.span(), ProblemKind::Settings(error)));
                continue;
            }
        };
        let spec = NodeSpec {
            trajectory,
            track,
            eud: node.eud,
            node_toml,
        };
        nodes.insert(id, spec);
    }
    nodes
}

/// A `[[nodes]]` entry's trajectory, at `span`: a route read and placed in the frame. A route that
/// cannot be is a problem, and a placeholder that never leaves `parse` stands in for it.
fn trajectory(
    raw: raw::Trajectory,
    span: &Range<usize>,
    context: Context<'_>,
    read: &mut impl FnMut(&Path) -> io::Result<String>,
    problems: &mut Vec<Problem>,
) -> Trajectory {
    match raw {
        raw::Trajectory::Static { pos, height_m } => Trajectory::Static(Position {
            point: pos,
            height: height_m,
        }),
        raw::Trajectory::RandomWaypoint {
            pos,
            height_m,
            area,
            speed_kmh,
            pause_s,
        } => Trajectory::RandomWaypoint {
            start: Position {
                point: pos,
                height: height_m,
            },
            model: RandomWaypoint {
                area,
                speed: speed_kmh,
                pause: pause_s.map(Duration::from),
            },
        },
        raw::Trajectory::Route {
            file,
            speed_kmh,
            offset_s,
            height_m,
        } => {
            let file = context.dir.join(file);
            let line = read(&file)
                .map_err(RouteError::Read)
                .and_then(|text| GeoLine::from_geojson(&text));
            if context.frame.is_none() {
                problems.push(Problem::at(
                    span.clone(),
                    ProblemKind::RouteWithoutGeoOrigin,
                ));
            }
            match (line, context.frame) {
                (Ok(line), Some(frame)) => Trajectory::Route(Route::new(
                    file,
                    RoutePath::new(&line, frame),
                    speed_kmh,
                    offset_s.into(),
                    height_m,
                )),
                (line, _) => {
                    if let Err(source) = line {
                        problems.push(Problem::at(
                            span.clone(),
                            ProblemKind::RouteFile { file, source },
                        ));
                    }
                    // Never leaves `parse`: a problem was pushed, so the scenario is invalid.
                    Trajectory::Static(Position {
                        point: Point::ORIGIN,
                        height: height_m,
                    })
                }
            }
        }
    }
}

/// The farthest step of any group member from the placement's start, east or north: a run has at
/// most one node per node ID, 254 (04 §9), so a member's column or row is at most 253.
const MAX_STEPS: u32 = 253;

/// Whether `placement` keeps every member a run can have within the frame: its farthest is.
fn placement_fits(placement: Placement) -> bool {
    match placement {
        Placement::Chain { start, spacing, .. } => start.stepped(MAX_STEPS, 0, spacing).is_some(),
        Placement::Grid {
            origin, spacing, ..
        } => origin.stepped(MAX_STEPS, MAX_STEPS, spacing).is_some(),
        // Between two finite corners.
        Placement::Random { .. } => true,
    }
}

/// The `[[groups]]` with their settings over `scenario`'s. A group whose settings do not make a
/// `node.toml` is a problem, and is left out.
fn groups(
    raw: Vec<toml::Spanned<raw::Group>>,
    scenario: &Settings,
    problems: &mut Vec<Problem>,
) -> Vec<toml::Spanned<Group>> {
    let mut groups = Vec::new();
    for group in raw {
        let span = group.span();
        let raw::Group {
            count,
            placement,
            mobility,
            eud,
            settings,
        } = group.into_inner();
        let mobility = mobility.map(|m| match m {
            raw::Mobility::RandomWaypoint {
                area,
                speed_kmh,
                pause_s,
            } => Mobility::RandomWaypoint(RandomWaypoint {
                area,
                speed: speed_kmh,
                pause: pause_s.map(Duration::from),
            }),
        });
        if !placement_fits(placement) {
            problems.push(Problem::at(span.clone(), ProblemKind::PlacementOutOfFrame));
        }
        match NodeSettings::merge(scenario, &settings) {
            Ok(settings) => groups.push(toml::Spanned::new(
                span,
                Group {
                    count,
                    placement,
                    mobility,
                    eud,
                    settings,
                },
            )),
            Err(error) => problems.push(Problem::at(span, ProblemKind::Settings(error))),
        }
    }
    groups
}

/// The size of the scenario's runs, from its number of `[[nodes]]`, its groups and `node_count`.
fn size(
    explicit: usize,
    groups: Vec<toml::Spanned<Group>>,
    node_count: Option<toml::Spanned<NodeCount>>,
) -> Result<Size, NonEmpty<Problem>> {
    let first_group = groups.first().map(toml::Spanned::span);
    let groups =
        NonEmpty::try_from_vec(groups.into_iter().map(toml::Spanned::into_inner).collect()).ok();
    let problem = match (groups, node_count) {
        (None, None) => {
            return NodeCount::of_len(explicit)
                .map(|count| Size::Fixed { count })
                .ok_or_else(|| {
                    NonEmpty::new(Problem {
                        span: None,
                        kind: ProblemKind::NoNodes,
                    })
                });
        }
        (None, Some(count)) => Problem::at(count.span(), ProblemKind::NodeCountWithoutGroups),
        (Some(_), None) => Problem {
            span: first_group,
            kind: ProblemKind::GroupsWithoutNodeCount,
        },
        (Some(groups), Some(count)) => {
            let span = count.span();
            let default = count.into_inner();
            match run::member_counts(explicit, groups, default) {
                Ok(groups) => return Ok(Size::Groups { groups, default }),
                Err(e) => Problem::at(span, ProblemKind::NodeCountDoesNotFit(e)),
            }
        }
    };
    Err(NonEmpty::new(problem))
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
