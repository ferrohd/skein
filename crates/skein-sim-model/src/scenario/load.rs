// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reading a scenario file: the TOML parser, then the checks across values (08 §2.4, ADR-091).

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::non_empty::{NonEmpty, both};
use skein_common::regulatory::Band;

use super::asserts::check::check_asserts;
use super::events::check::{Capabilities, Sorted, check_timeline};
use super::events::state::Uplink;
use super::events::{Event, Timeline};
use super::model::{GroupCount, Mobility, Placement, Route, Trajectory};
use super::report::LoadError;
use super::settings::{self, NodeSettings, Settings};
use super::traffic::check::{Gateways, check_traffic};
use super::values::{NodeCount, RouteFile};
use super::{Group, NodeSpec, Problem, ProblemKind, Scenario, ScenarioError, Size, raw, run};
use crate::geo::{Area, LocalFrame, Point, Position};
use crate::ids::Seed;
use crate::mobility::{GeoLine, RandomWaypoint, RouteError, RoutePath, Track};
use crate::propagation::{Bands, Propagation};
use crate::units::{Height, Interval, Seconds, Speed};

impl Scenario {
    /// Reads and checks the scenario file at `path`, and the route files it names, each once.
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

    /// Checks the scenario `text`, for tests (feature `test-util`): as [`Self::load`] checks a
    /// file's, as if the file were `scenario.toml`, with no route file to read; a route the text
    /// names cannot be read.
    ///
    /// # Errors
    /// [`LoadError::Invalid`] when the text is not a valid scenario, with each problem at its line.
    #[cfg(any(test, feature = "test-util"))]
    pub fn from_text(text: &str) -> Result<Self, LoadError> {
        Self::parse(text, Path::new(""), &mut |file| {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                file.display().to_string(),
            ))
        })
        .map_err(|error| LoadError::invalid(Path::new("scenario.toml"), text.to_owned(), error))
    }

    /// Checks a scenario's text, and keeps it. Route files are resolved against `dir`, the
    /// scenario's directory, and read with `read`, each once; the scenario keeps their text too.
    ///
    /// # Errors
    /// [`ScenarioError`] when the text is not a valid scenario.
    pub(crate) fn parse(
        text: &str,
        dir: &Path,
        read: &mut impl FnMut(&Path) -> io::Result<String>,
    ) -> Result<Self, ScenarioError> {
        let raw: raw::Scenario = toml::from_str(text).map_err(ScenarioError::Toml)?;
        let mut problems = Vec::new();
        let frame = raw.geo_origin.map(LocalFrame::new);
        let duration: Duration = raw.duration_s.into();
        let mut routes = RouteFiles::new(dir, read);
        let nodes = explicit_nodes(
            raw.nodes,
            &raw.settings,
            Context {
                frame: frame.as_ref(),
                seed: raw.seed,
                duration,
            },
            &mut routes,
            &mut problems,
        );
        let capabilities = capabilities(&nodes);
        let events = timeline(raw.events, duration, &capabilities);
        let groups = groups(raw.groups, &raw.settings, &mut problems);
        let group_spans: Vec<Range<usize>> = groups.iter().map(toml::Spanned::span).collect();
        let gateways = gateways(&capabilities, &groups);
        let traffic = check_traffic(
            raw.traffic
                .into_iter()
                .map(|t| (t.span(), t.into_inner()))
                .collect(),
            &capabilities,
            gateways,
            duration,
        )
        .map_err(|problems| {
            problems.mapped(|(span, p)| Problem::at(span, ProblemKind::Traffic(p)))
        });
        // Asserts name flows: they are checked once the flows are, against them.
        let asserts = match &traffic {
            Ok(flows) => check_asserts(
                raw.asserts
                    .into_iter()
                    .map(|a| (a.span(), a.into_inner()))
                    .collect(),
                flows,
                &nodes.keys().copied().collect(),
                duration,
            )
            .map_err(|problems| {
                problems.mapped(|(span, p)| Problem::at(span, ProblemKind::Assert(p)))
            }),
            Err(_) => Ok(Vec::new()),
        };
        let size = size(nodes.len(), groups, raw.node_count);
        let others = NonEmpty::try_from_vec(problems).map_or(Ok(()), Err);
        // Put in the file's order (`in_file_order`) whatever their order here: each part's problems
        // are at tables of its own.
        let (((), events), ((traffic, asserts), size)) =
            both(both(others, events), both(both(traffic, asserts), size))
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
            asserts,
            source: text.to_owned(),
            routes: routes.texts,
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
}

/// `problems` in the order of their positions in the file; problems without one first.
fn in_file_order(mut problems: NonEmpty<Problem>) -> NonEmpty<Problem> {
    // A stable sort keeps the order of the checks among problems at one place.
    problems.sort_by_key(|p| p.span.as_ref().map(|span| span.start));
    problems
}

/// What each `[[nodes]]` entry can do, from its `node.toml`.
fn capabilities(nodes: &BTreeMap<NodeId, NodeSpec>) -> BTreeMap<NodeId, Capabilities> {
    nodes
        .iter()
        .map(|(&id, spec)| {
            let capabilities = Capabilities {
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
fn gateways(nodes: &BTreeMap<NodeId, Capabilities>, groups: &[toml::Spanned<Group>]) -> Gateways {
    let explicit = nodes.values().any(|c| c.uplink.is_some());
    let fixed_group = groups
        .iter()
        .map(toml::Spanned::get_ref)
        .any(|g| match g.count {
            GroupCount::Exactly(_) => g.settings.is_gateway(),
            GroupCount::Rest => false,
        });
    if explicit || fixed_group {
        Gateways::InEveryRun
    } else {
        Gateways::NotInEveryRun
    }
}

/// The events, read against the `[[nodes]]`, in time order (file order within a time), checked as
/// a timeline.
///
/// # Errors
/// The events that cannot be read, in file order, then those the timeline's check refuses.
fn timeline(
    raw: Vec<toml::Spanned<raw::events::RawEvent>>,
    end: Duration,
    nodes: &BTreeMap<NodeId, Capabilities>,
) -> Result<Timeline, NonEmpty<Problem>> {
    let at = |span, problem| Problem::at(span, ProblemKind::Event(problem));
    let mut events = Vec::new();
    let mut unread = Vec::new();
    for raw in raw {
        let span = raw.span();
        match Event::read(raw.into_inner(), nodes) {
            Ok(event) => events.push((span, event)),
            Err(problem) => unread.push(at(span, problem)),
        }
    }
    let unread = NonEmpty::try_from_vec(unread).map_or(Ok(()), Err);
    let checked = check_timeline(Sorted::new(events), end, nodes)
        .map_err(|problems| problems.mapped(|(span, problem)| at(span, problem)));
    both(unread, checked).map(|((), timeline)| timeline)
}

/// What the `[[nodes]]` need of the scenario for their tracks.
#[derive(Debug, Clone, Copy)]
struct Context<'a> {
    /// The local frame, if the scenario has a `geo_origin`.
    frame: Option<&'a LocalFrame>,
    /// The run's seed, of random waypoints.
    seed: Seed,
    /// The run's duration, until which tracks go.
    duration: Duration,
}

/// The route files of a scenario in `dir`, read with `read`: each once, however many nodes drive
/// it, so every node drives the text the scenario keeps.
struct RouteFiles<'a, R> {
    dir: &'a Path,
    read: &'a mut R,
    /// The files read, by their path within `dir`.
    texts: BTreeMap<RouteFile, String>,
}

impl<'a, R: FnMut(&Path) -> io::Result<String>> RouteFiles<'a, R> {
    const fn new(dir: &'a Path, read: &'a mut R) -> Self {
        Self {
            dir,
            read,
            texts: BTreeMap::new(),
        }
    }

    /// Where `file` is: resolved against the scenario's directory.
    fn resolve(&self, file: &RouteFile) -> PathBuf {
        self.dir.join(file)
    }

    /// The text of `file`, read the first time it is asked for. A file that cannot be read is
    /// tried again the next time.
    fn text(&mut self, file: RouteFile) -> io::Result<&str> {
        match self.texts.entry(file) {
            Entry::Occupied(entry) => Ok(entry.into_mut()),
            Entry::Vacant(entry) => {
                let text = (self.read)(&self.dir.join(entry.key()))?;
                Ok(entry.insert(text))
            }
        }
    }
}

/// The `[[nodes]]` by ID, with their routes read and placed in the frame, their tracks, and their
/// `node.toml` from their settings over `scenario`'s. A node ID used again is a problem; its node is
/// left out.
fn explicit_nodes(
    raw: Vec<raw::Node>,
    scenario: &Settings,
    context: Context<'_>,
    routes: &mut RouteFiles<'_, impl FnMut(&Path) -> io::Result<String>>,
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
        let trajectory = trajectory(
            node.trajectory.into_inner(),
            &span,
            context,
            routes,
            problems,
        );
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
    routes: &mut RouteFiles<'_, impl FnMut(&Path) -> io::Result<String>>,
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
            model: random_waypoint(area, speed_kmh, pause_s),
        },
        raw::Trajectory::Route {
            file,
            speed_kmh,
            offset_s,
            height_m,
        } => {
            let path = routes.resolve(&file);
            let line = routes
                .text(file)
                .map_err(RouteError::Read)
                .and_then(GeoLine::from_geojson);
            if context.frame.is_none() {
                problems.push(Problem::at(
                    span.clone(),
                    ProblemKind::RouteWithoutGeoOrigin,
                ));
            }
            match (line, context.frame) {
                (Ok(line), Some(frame)) => Trajectory::Route(Route::new(
                    path,
                    RoutePath::new(&line, frame),
                    speed_kmh,
                    offset_s.into(),
                    height_m,
                )),
                (line, _) => {
                    if let Err(source) = line {
                        problems.push(Problem::at(
                            span.clone(),
                            ProblemKind::RouteFile { file: path, source },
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

/// A random waypoint (ADR-104) as a `[[nodes]]` trajectory or a group's mobility writes it: where
/// its destinations are, its speeds, and its pauses in seconds.
fn random_waypoint(
    area: Area,
    speed_kmh: Interval<Speed>,
    pause_s: Interval<Seconds>,
) -> RandomWaypoint {
    RandomWaypoint {
        area,
        speed: speed_kmh,
        pause: pause_s.map(Duration::from),
    }
}

/// The farthest step of any group member from the placement's start, east or north: a run has at
/// most one node per node ID, 254 (04 §9), so a member's column or row is at most 253.
pub(super) const MAX_STEPS: u32 = 253;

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
            } => Mobility::RandomWaypoint(random_waypoint(area, speed_kmh, pause_s)),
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
