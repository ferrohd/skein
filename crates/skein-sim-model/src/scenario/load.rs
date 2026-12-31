// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Reading a scenario file: the TOML parser, then the checks across values (08 §2.4, ADR-091).

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::non_empty::{NonEmpty, both};
use skein_common::radio::Band;

use super::events::check::Capabilities;
use super::model::{GroupCount, Mobility, Placement, Route, Trajectory};
use super::report::LoadError;
use super::run::{Unbuilt, capabilities, members, tables_of};
use super::script::{Script, Site, TableProblem, Tables};
use super::settings::{NodeSettings, Settings};
use super::targets::GroupName;
use super::traffic::check::Gateways;
use super::values::{NodeCount, RouteFile};
use super::{Group, NodeSpec, Problem, ProblemKind, Scenario, ScenarioError, Size, raw, run};
use crate::geo::{Area, LocalFrame, Position};
use crate::ids::Seed;
use crate::mobility::{GeoLine, RandomWaypoint, RouteError, RoutePath};
use crate::propagation::{Bands, Propagation};
use crate::units::{Interval, Seconds, Speed};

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
        let frame = raw.geo_origin.map(LocalFrame::new);
        let duration: Duration = raw.duration_s.into();
        let mut routes = RouteFiles::new(dir, read);
        let Explicit {
            capabilities,
            nodes,
        } = explicit_nodes(
            raw.nodes,
            &raw.settings,
            Context {
                frame: frame.as_ref(),
                seed: raw.seed,
                duration,
            },
            &mut routes,
        );
        let (groups, grouped) = groups(raw.groups, &raw.settings);
        let group_spans: Vec<Range<usize>> = groups.iter().map(toml::Spanned::span).collect();
        let gateways = gateways(&capabilities, &groups);
        let script = Script::new(raw.events, raw.traffic, raw.asserts);
        let sized = sized(
            &script,
            &capabilities,
            size(capabilities.len(), groups, raw.node_count),
            gateways,
            (raw.seed, duration),
        );
        // Put in the file's order (`in_file_order`) whatever their order here: each part's problems
        // are at tables of its own.
        let ((nodes, ()), (size, tables)) = both(both(nodes, grouped), sized)
            .map_err(|problems| ScenarioError::Invalid(in_file_order(problems)))?;
        let Tables { traffic, .. } = tables;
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
            script,
            gateways,
            traffic,
            source: text.to_owned(),
            routes: routes.texts,
        };
        // The default run cannot fail (`default_run`): its group members' walks are within the
        // trip limit, checked here once, and its tables were checked above. `[[nodes]]` were
        // checked with their tracks.
        match scenario.walk_default_run() {
            Ok(_) => Ok(scenario),
            Err(Unbuilt::Walk(walk)) => {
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
            Err(Unbuilt::Tables(problems)) => Err(ScenarioError::Invalid(in_file_order(
                problems.mapped(table_problem),
            ))),
        }
    }
}

/// `problems` in the order of their positions in the file; problems without one first.
fn in_file_order(mut problems: NonEmpty<Problem>) -> NonEmpty<Problem> {
    // A stable sort keeps the order of the checks among problems at one place.
    problems.sort_by_key(|p| p.span.as_ref().map(|span| span.start));
    problems
}

/// A table's problem in the default run, at its table.
fn table_problem((site, problem): (Site, TableProblem)) -> Problem {
    let kind = match problem {
        TableProblem::Target(p) => ProblemKind::Target(p),
        TableProblem::Event(p) => ProblemKind::Event(p),
        TableProblem::Traffic(p) => ProblemKind::Traffic(p),
        TableProblem::Assert(p) => ProblemKind::Assert(p),
    };
    Problem::at(site.span, kind)
}

/// The size, and the default run's tables, checked as every run's are (`run::tables_of`), each
/// problem at its table. If the size does not fit the nodes and groups, its problem is reported,
/// with the tables' against the `[[nodes]]` alone unless one names a group, whose members are then
/// unknown.
fn sized(
    script: &Script,
    nodes: &BTreeMap<NodeId, Capabilities>,
    size: Result<Size, NonEmpty<Problem>>,
    gateways: Gateways,
    run: (Seed, Duration),
) -> Result<(Size, Tables), NonEmpty<Problem>> {
    let tables = |groups: &[run::Member<'_>]| {
        tables_of(script, nodes, groups, gateways, run)
            .map_err(|problems| problems.mapped(table_problem))
    };
    match size {
        Ok(size) => {
            let groups = match &size {
                Size::Groups { groups, .. } => members(
                    nodes,
                    groups.iter().map(|(group, members)| (group, *members)),
                ),
                Size::Fixed { .. } => Vec::new(),
            };
            let tables = tables(&groups);
            tables.map(|tables| (size, tables))
        }
        Err(mut problems) => {
            if !script.names_groups()
                && let Err(more) = tables(&[])
            {
                problems.extend(more);
            }
            Err(problems)
        }
    }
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

/// The `[[nodes]]` whose settings make a `node.toml`, by ID.
struct Explicit {
    /// What each can do: the later checks read it, whether or not its trajectory is one.
    capabilities: BTreeMap<NodeId, Capabilities>,
    /// Each with its trajectory and track; or every problem of the `[[nodes]]`.
    nodes: Result<BTreeMap<NodeId, NodeSpec>, NonEmpty<Problem>>,
}

/// The `[[nodes]]` by ID, with their routes read and placed in the frame, their tracks, and their
/// `node.toml` from their settings over `scenario`'s. A node ID used again is a problem, as are
/// settings that make no `node.toml`; such a node is left out.
fn explicit_nodes(
    raw: Vec<raw::Node>,
    scenario: &Settings,
    context: Context<'_>,
    routes: &mut RouteFiles<'_, impl FnMut(&Path) -> io::Result<String>>,
) -> Explicit {
    let mut capabilities = BTreeMap::new();
    let mut nodes = BTreeMap::new();
    let mut problems = Vec::new();
    for node in raw {
        let id = *node.id.get_ref();
        if capabilities.contains_key(&id) {
            problems.push(Problem::at(
                node.id.span(),
                ProblemKind::DuplicateNodeId(id),
            ));
            continue;
        }
        let span = node.trajectory.span();
        let moves = trajectory(node.trajectory.into_inner(), &span, context, routes).and_then(
            |trajectory| {
                let track = trajectory
                    .track(id, context.seed, context.duration)
                    .map_err(|source| {
                        NonEmpty::new(Problem::at(
                            span,
                            ProblemKind::TooManyTrips { node: id, source },
                        ))
                    })?;
                Ok((trajectory, track))
            },
        );
        let node_toml = match NodeSettings::merge(scenario, &node.settings) {
            Ok(settings) => settings.node_toml(id),
            Err(error) => {
                problems.extend(moves.err().into_iter().flatten());
                problems.push(Problem::at(node.id.span(), ProblemKind::Settings(error)));
                continue;
            }
        };
        capabilities.insert(id, self::capabilities(&node_toml, node.eud));
        match moves {
            Ok((trajectory, track)) => {
                let spec = NodeSpec {
                    trajectory,
                    track,
                    eud: node.eud,
                    node_toml,
                };
                nodes.insert(id, spec);
            }
            Err(found) => problems.extend(found),
        }
    }
    Explicit {
        capabilities,
        nodes: NonEmpty::try_from_vec(problems).map_or(Ok(nodes), Err),
    }
}

/// A `[[nodes]]` entry's trajectory, at `span`: a route read and placed in the frame.
///
/// # Errors
/// A route in a scenario without `geo_origin`, then a route file that is not a route.
fn trajectory(
    raw: raw::Trajectory,
    span: &Range<usize>,
    context: Context<'_>,
    routes: &mut RouteFiles<'_, impl FnMut(&Path) -> io::Result<String>>,
) -> Result<Trajectory, NonEmpty<Problem>> {
    match raw {
        raw::Trajectory::Static { pos, height_m } => Ok(Trajectory::Static(Position {
            point: pos,
            height: height_m,
        })),
        raw::Trajectory::RandomWaypoint {
            pos,
            height_m,
            area,
            speed_kmh,
            pause_s,
        } => Ok(Trajectory::RandomWaypoint {
            start: Position {
                point: pos,
                height: height_m,
            },
            model: random_waypoint(area, speed_kmh, pause_s),
        }),
        raw::Trajectory::Route {
            file,
            speed_kmh,
            offset_s,
            height_m,
        } => {
            let path = routes.resolve(&file);
            let frame = context.frame.ok_or_else(|| {
                NonEmpty::new(Problem::at(
                    span.clone(),
                    ProblemKind::RouteWithoutGeoOrigin,
                ))
            });
            let line = routes
                .text(file)
                .map_err(RouteError::Read)
                .and_then(GeoLine::from_geojson)
                .map_err(|source| {
                    let file = path.clone();
                    NonEmpty::new(Problem::at(
                        span.clone(),
                        ProblemKind::RouteFile { file, source },
                    ))
                });
            both(frame, line).map(|(frame, line)| {
                Trajectory::Route(Route::new(
                    path,
                    RoutePath::new(&line, frame),
                    speed_kmh,
                    offset_s.into(),
                    height_m,
                ))
            })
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

/// The `[[groups]]` with their settings over `scenario`'s, and their problems: a name another group
/// has, a placement that puts a member beyond any finite coordinate, and settings that do not make
/// a `node.toml`, whose group is left out.
fn groups(
    raw: Vec<toml::Spanned<raw::Group>>,
    scenario: &Settings,
) -> (Vec<toml::Spanned<Group>>, Result<(), NonEmpty<Problem>>) {
    let mut groups = Vec::new();
    let mut problems = Vec::new();
    let mut names = BTreeSet::new();
    for group in raw {
        let span = group.span();
        let raw::Group {
            name,
            count,
            placement,
            mobility,
            eud,
            settings,
        } = group.into_inner();
        let name = name.and_then(|name| {
            let name_span = name.span();
            let name: GroupName = name.into_inner();
            if names.insert(name.clone()) {
                Some(name)
            } else {
                problems.push(Problem::at(
                    name_span,
                    ProblemKind::DuplicateGroupName(name),
                ));
                None
            }
        });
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
                    name,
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
    (groups, NonEmpty::try_from_vec(problems).map_or(Ok(()), Err))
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
