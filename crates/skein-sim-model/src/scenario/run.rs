// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run: a scenario at one size, every node with its ID, trajectory, track and `node.toml`.

use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::iter;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::config::{self, Assessment, NodeToml, PreviewInputs};
use skein_common::identity::{MeshId, NodeId};
use skein_common::non_empty::NonEmpty;
use thiserror::Error;

use super::asserts::Assert;
use super::events::Timeline;
use super::model::{Eud, GroupCount, Mobility, Placement, Trajectory};
use super::traffic::Flow;
use super::values::{NodeCount, NodeCountError, ScenarioName};
use super::{Group, Scenario, Size};
use crate::geo::Position;
use crate::ids::Seed;
use crate::mobility::{TooManyTrips, Track, random_place};
use crate::propagation::Bands;

/// A size that does not fit a scenario's nodes and groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CountError {
    /// Fewer nodes than the `[[nodes]]` and the fixed-size groups have.
    #[error("{count} nodes are fewer than the {needed} the [[nodes]] and fixed-size groups have")]
    TooFew {
        /// The size asked for.
        count: NodeCount,
        /// The nodes and fixed-size groups' members.
        needed: usize,
    },
    /// No group takes the rest, and the size is not what the nodes and groups have.
    #[error(
        "{count} nodes are not the {exact} the [[nodes]] and groups have, and no group has \
         count = \"rest\""
    )]
    NoGroupTakesTheRest {
        /// The size asked for.
        count: NodeCount,
        /// The nodes and groups' members.
        exact: usize,
    },
}

/// Why a scenario has no run of a size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SizeError {
    /// A size asked of a scenario without groups.
    #[error("the scenario has no [[groups]]: a run has its {nodes} [[nodes]], not {asked}")]
    NotScalable {
        /// The size asked for.
        asked: NodeCount,
        /// The scenario's nodes.
        nodes: NodeCount,
    },
    /// The size does not fit the nodes and groups.
    #[error(transparent)]
    Count(#[from] CountError),
    /// A group member's random waypoint at this size needs more trips than the limit (ADR-104).
    #[error("node {node}")]
    TooManyTrips {
        /// The node.
        node: NodeId,
        /// Why.
        #[source]
        source: TooManyTrips,
    },
}

/// Why a scenario has no run of a recorded size ([`Scenario::recorded_run`]).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RebuildError {
    /// The size is no node count.
    #[error(transparent)]
    Count(#[from] NodeCountError),
    /// The scenario has no run of it.
    #[error(transparent)]
    Size(#[from] SizeError),
    /// The scenario's one size is another.
    #[error("the run had {nodes} nodes, and its scenario has {scenario}: not the run's scenario")]
    NotItsScenario {
        /// The run's.
        nodes: u8,
        /// The scenario's.
        scenario: NodeCount,
    },
}

/// A group member's walk over the trip limit: the group, counted from 1, and the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GroupWalk {
    pub(super) group: NonZeroUsize,
    pub(super) node: NodeId,
    pub(super) source: TooManyTrips,
}

impl SizeError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NotScalable { .. } => "not-scalable",
            Self::Count(CountError::TooFew { .. }) => "too-few-nodes",
            Self::Count(CountError::NoGroupTakesTheRest { .. }) => "no-group-takes-the-rest",
            Self::TooManyTrips { .. } => "too-many-trips",
        }
    }
}

impl GroupCount {
    /// The members it has in every run: its count, or none for a share of the rest.
    fn fixed(self) -> usize {
        match self {
            Self::Exactly(n) => usize::from(n.get()),
            Self::Rest => 0,
        }
    }
}

/// Each group of `groups` with its members in a run of `count` nodes with `explicit` `[[nodes]]`.
pub(super) fn member_counts<G: Borrow<Group>>(
    explicit: usize,
    groups: NonEmpty<G>,
    count: NodeCount,
) -> Result<NonEmpty<(G, usize)>, CountError> {
    // At most 254 per group (NodeCount): no sum here comes near usize::MAX.
    let fixed = groups
        .iter()
        .map(|g| Borrow::<Group>::borrow(g).count.fixed())
        .fold(0, usize::saturating_add);
    let needed = explicit.saturating_add(fixed);
    let total = usize::from(count.get());
    let rest = total
        .checked_sub(needed)
        .ok_or(CountError::TooFew { count, needed })?;
    let sharing = groups
        .iter()
        .filter(|g| Borrow::<Group>::borrow(*g).count == GroupCount::Rest)
        .count();
    let (share, extra) = match NonZeroUsize::new(sharing) {
        Some(sharing) => (rest / sharing, rest % sharing),
        // No group takes a share, and none is left over.
        None if rest == 0 => (0, 0),
        None => {
            return Err(CountError::NoGroupTakesTheRest {
                count,
                exact: needed,
            });
        }
    };
    let mut taken = 0_usize;
    Ok(groups.mapped(|g| {
        let members = match Borrow::<Group>::borrow(&g).count {
            GroupCount::Exactly(n) => usize::from(n.get()),
            GroupCount::Rest => {
                // At most the number of groups.
                taken = taken.saturating_add(1);
                share.saturating_add(usize::from(taken <= extra))
            }
        };
        (g, members)
    }))
}

/// Where a node of a run comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    /// A `[[nodes]]` entry.
    Node,
    /// A group's member.
    Group {
        /// The group, counted from 1 in file order.
        group: NonZeroUsize,
        /// The member, counted from 0 in ID order.
        member: usize,
    },
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node => f.write_str("node"),
            Self::Group { group, member } => write!(f, "group {group} #{member}"),
        }
    }
}

/// A node of a run.
#[derive(Debug, Clone, PartialEq)]
pub struct RunNode {
    origin: Origin,
    trajectory: Trajectory,
    track: Track,
    eud: Option<Eud>,
    node_toml: NodeToml,
}

impl RunNode {
    /// Where it comes from in the scenario.
    #[must_use]
    pub(crate) const fn origin(&self) -> Origin {
        self.origin
    }

    /// How it moves, as the scenario has it.
    #[must_use]
    pub(crate) const fn trajectory(&self) -> &Trajectory {
        &self.trajectory
    }

    /// Its movement through the run: where it is at any time (ADR-103).
    #[must_use]
    pub(crate) const fn track(&self) -> &Track {
        &self.track
    }

    /// Its end-user device, if any.
    #[must_use]
    pub const fn eud(&self) -> Option<Eud> {
        self.eud
    }

    /// The `node.toml` the testbed writes for it (ADR-090).
    #[must_use]
    pub const fn node_toml(&self) -> &NodeToml {
        &self.node_toml
    }
}

/// A scenario at one size.
#[derive(Debug, Clone)]
pub struct Run {
    name: ScenarioName,
    duration: Duration,
    seed: Seed,
    bands: Bands,
    nodes: BTreeMap<NodeId, RunNode>,
    events: Timeline,
    traffic: Vec<Flow>,
    asserts: Vec<Assert>,
}

impl Run {
    /// The scenario's name.
    #[must_use]
    pub const fn name(&self) -> &ScenarioName {
        &self.name
    }

    /// How long it lasts.
    #[must_use]
    pub const fn duration(&self) -> Duration {
        self.duration
    }

    /// The seed of its random choices.
    #[must_use]
    pub const fn seed(&self) -> Seed {
        self.seed
    }

    /// Each band's propagation.
    #[must_use]
    pub(crate) const fn bands(&self) -> &Bands {
        &self.bands
    }

    /// Its nodes, by ID.
    #[must_use]
    pub const fn nodes(&self) -> &BTreeMap<NodeId, RunNode> {
        &self.nodes
    }

    /// Its events, in time order (file order within a time). They name only `[[nodes]]`, which
    /// every run has.
    #[must_use]
    pub const fn events(&self) -> &Timeline {
        &self.events
    }

    /// Its flows, between `[[nodes]]` like the events.
    #[must_use]
    pub fn traffic(&self) -> &[Flow] {
        &self.traffic
    }

    /// Its asserts (ADR-127), of `[[nodes]]` and flows like the events.
    #[must_use]
    pub fn asserts(&self) -> &[Assert] {
        &self.asserts
    }

    /// Runs the node's own checks (05 §4) on every node with an image's configuration: what each
    /// node would do with its `node.toml`, band by band. In ID order, each with its node.
    ///
    /// The passphrase is assumed ([`config::preview`]): a run's is made per run by the testbed
    /// (S2.02), valid by its type, and never in a scenario.
    pub fn assess<'r, 'i>(
        &'r self,
        image: &'i ImageConfig,
    ) -> impl Iterator<Item = (NodeId, &'r RunNode, Assessment<MeshId>)> + use<'r, 'i> {
        self.nodes.iter().map(|(&id, node)| {
            let assessment = config::preview(&PreviewInputs {
                defaults_toml: &image.defaults_toml,
                node_toml: Some(node.node_toml.as_str()),
                profiles_json: &image.profiles_json,
            });
            (id, node, assessment)
        })
    }
}

impl Scenario {
    /// The run of [`Self::default_size`]: checked when the scenario loaded, so it always exists.
    ///
    /// # Panics
    /// Never: loading walked this run's random waypoints, within the trip limit.
    #[must_use]
    pub fn default_run(&self) -> Run {
        #[expect(
            clippy::expect_used,
            reason = "an invariant: the scenario walked its default run when it loaded (parse)"
        )]
        self.walk_default_run()
            .expect("a loaded scenario's default run is within the trip limit")
    }

    /// The run of [`Self::default_size`], or the first group member whose walk needs too many
    /// trips; `parse` checks it once, so [`Self::default_run`] cannot fail.
    pub(super) fn walk_default_run(&self) -> Result<Run, GroupWalk> {
        match &self.size {
            Size::Fixed { .. } => self.run(iter::empty()),
            Size::Groups { groups, .. } => {
                self.run(groups.iter().map(|(group, members)| (group, *members)))
            }
        }
    }

    /// The run of `size` nodes.
    ///
    /// # Errors
    /// [`SizeError`] when the scenario has no groups, so only its default size, `size` does not
    /// fit its nodes and groups, or a group member's walk at this size needs too many trips.
    pub fn run_of(&self, size: NodeCount) -> Result<Run, SizeError> {
        match &self.size {
            Size::Fixed { count } => Err(SizeError::NotScalable {
                asked: size,
                nodes: *count,
            }),
            Size::Groups { groups, .. } => {
                let members = member_counts(self.nodes.len(), groups.mapped_ref(|(g, _)| g), size)?;
                self.run(members.into_iter())
                    .map_err(|walk| SizeError::TooManyTrips {
                        node: walk.node,
                        source: walk.source,
                    })
            }
        }
    }

    /// The run of the size asked for, `size`, else of [`Self::default_size`]: `skein-sim check`'s
    /// and `run`'s `--nodes`.
    ///
    /// # Errors
    /// [`SizeError`] as [`Self::run_of`] gives it for `size`.
    pub fn run_of_size(&self, size: Option<NodeCount>) -> Result<Run, SizeError> {
        size.map_or_else(|| Ok(self.default_run()), |size| self.run_of(size))
    }

    /// The run of `nodes` nodes, the size a run's `run.toml` records: [`Self::run_of`] it for a
    /// scenario with groups, else its one run, which must have that size.
    ///
    /// # Errors
    /// [`RebuildError`] if `nodes` is no size of the scenario's runs.
    pub fn recorded_run(&self, nodes: u8) -> Result<Run, RebuildError> {
        match &self.size {
            Size::Groups { .. } => Ok(self.run_of(NodeCount::try_from(i64::from(nodes))?)?),
            Size::Fixed { count } if count.get() == nodes => Ok(self.default_run()),
            Size::Fixed { count } => Err(RebuildError::NotItsScenario {
                nodes,
                scenario: *count,
            }),
        }
    }

    /// The run with these groups' members, or the first member whose walk needs too many trips.
    fn run<'g>(&self, members: impl Iterator<Item = (&'g Group, usize)>) -> Result<Run, GroupWalk> {
        let mut nodes = BTreeMap::new();
        for (&id, spec) in &self.nodes {
            let node = RunNode {
                origin: Origin::Node,
                trajectory: spec.trajectory.clone(),
                track: spec.track.clone(),
                eud: spec.eud,
                node_toml: spec.node_toml.clone(),
            };
            nodes.insert(id, node);
        }
        let numbers = iter::successors(Some(NonZeroUsize::MIN), |n| n.checked_add(1));
        let members = members.zip(numbers).flat_map(|((group, members), number)| {
            (0..members).map(move |member| (group, number, member, members))
        });
        // A run has at most as many nodes as there are node IDs (NodeCount), so there are enough
        // free IDs for every group member.
        let free = NodeId::all().filter(|id| !self.nodes.contains_key(id));
        for ((group, number, member, members), id) in members.zip(free) {
            let position = place(group.placement, member, members, self.seed, id);
            let trajectory = match group.mobility {
                None => Trajectory::Static(position),
                Some(Mobility::RandomWaypoint(model)) => Trajectory::RandomWaypoint {
                    start: position,
                    model,
                },
            };
            let track = trajectory
                .track(id, self.seed, self.duration)
                .map_err(|source| GroupWalk {
                    group: number,
                    node: id,
                    source,
                })?;
            let node = RunNode {
                origin: Origin::Group {
                    group: number,
                    member,
                },
                trajectory,
                track,
                eud: group.eud,
                node_toml: group.settings.node_toml(id),
            };
            nodes.insert(id, node);
        }
        Ok(Run {
            name: self.name.clone(),
            duration: self.duration,
            seed: self.seed,
            bands: self.bands,
            nodes,
            events: self.events.clone(),
            traffic: self.traffic.clone(),
            asserts: self.asserts.clone(),
        })
    }
}

/// Node `id`, member `member` of `members`, placed by `placement` in the run of `seed`; a chain or a
/// grid that `super::load::placement_fits` checked.
fn place(placement: Placement, member: usize, members: usize, seed: Seed, id: NodeId) -> Position {
    let (start, spacing, height, column, row) = match placement {
        Placement::Random { area, height } => return random_place(&area, height, seed, id),
        Placement::Chain {
            start,
            spacing,
            height,
        } => (start, spacing, height, member, 0),
        Placement::Grid {
            origin,
            spacing,
            columns,
            height,
        } => {
            let columns = columns.map_or_else(|| ceil_sqrt(members), NonZeroUsize::from);
            (origin, spacing, height, member % columns, member / columns)
        }
    };
    #[expect(
        clippy::expect_used,
        reason = "an invariant: a member's column and row are below the number of node IDs, and \
                  the scenario checked the placement at the farthest of them (placement_fits)"
    )]
    let point = u32::try_from(column)
        .ok()
        .zip(u32::try_from(row).ok())
        .and_then(|(east, north)| start.stepped(east, north, spacing))
        .expect("a checked placement keeps every member within the frame");
    Position { point, height }
}

/// The smallest c with c² ≥ n, and 1 for n = 0: the side of the smallest square holding n.
fn ceil_sqrt(n: usize) -> NonZeroUsize {
    let root = n.isqrt();
    let side = if root.checked_mul(root).is_some_and(|square| square < n) {
        root.saturating_add(1)
    } else {
        root
    };
    NonZeroUsize::new(side).unwrap_or(NonZeroUsize::MIN)
}

/// What the node checks need of a node image: its `defaults.toml` and `profiles.json` (ADR-076).
#[derive(Debug, Clone)]
pub struct ImageConfig {
    defaults_toml: String,
    profiles_json: String,
}

/// An image configuration file that cannot be read.
#[derive(Debug, Error)]
#[error("cannot read {}", path.display())]
pub struct ImageConfigError {
    path: PathBuf,
    #[source]
    source: io::Error,
}

impl ImageConfigError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        if self.source.kind() == io::ErrorKind::NotFound {
            "image-config-missing"
        } else {
            "image-config-unreadable"
        }
    }
}

impl ImageConfig {
    /// The configuration from its two files' content, for tests (feature `test-util`).
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub const fn new(defaults_toml: String, profiles_json: String) -> Self {
        Self {
            defaults_toml,
            profiles_json,
        }
    }

    /// The reference node's configuration, `skein-common`'s fixtures, which Nix writes (ADR-077;
    /// the reference node, ADR-085 item 8), for tests (feature `test-util`).
    #[cfg(any(test, feature = "test-util"))]
    #[must_use]
    pub fn reference() -> Self {
        use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
        Self::new(DEFAULTS_TOML.to_owned(), PROFILES_JSON.to_owned())
    }

    /// Reads `defaults.toml` and `profiles.json` from `dir`: an image's `/etc/skein`.
    ///
    /// # Errors
    /// [`ImageConfigError`] when either file cannot be read.
    pub fn load(dir: &Path) -> Result<Self, ImageConfigError> {
        let read = |name: &str| {
            let path = dir.join(name);
            fs::read_to_string(&path).map_err(|source| ImageConfigError { path, source })
        };
        Ok(Self {
            defaults_toml: read("defaults.toml")?,
            profiles_json: read("profiles.json")?,
        })
    }
}
