// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run: a scenario at one size, every node with its ID, trajectory, track and `node.toml`.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::iter;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::config::{self, Assessment, Inputs, NodeId, NodeToml};
use skein_common::non_empty::NonEmpty;
use thiserror::Error;

use super::events::Event;
use super::model::{Bands, Eud, GroupCount, Placement, Position, Trajectory};
use super::settings::SettingsError;
use super::traffic::Traffic;
use super::values::{Meters, NodeCount, Point, ScenarioName, Seed};
use super::{Group, Scenario, Size};
use crate::mobility::Track;

/// The passphrase the node checks run with: `assess` judges the bands only for a provisioned node.
/// A run's real passphrase is made per run by the testbed (S2.02) and is never in a scenario.
const CHECK_PASSPHRASE: &[u8] = b"skein-sim-check";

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
#[derive(Debug, Error)]
pub enum ExpandError {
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
    /// A node's merged settings are not a `node.toml` (a bug: each part was checked).
    #[error("node {id}: its settings do not make a node.toml")]
    Settings {
        /// The node.
        id: NodeId,
        /// Why.
        #[source]
        source: SettingsError,
    },
    /// A group member's place is beyond any finite coordinate.
    #[error("node {id}: its placement is beyond any finite coordinate")]
    OutOfFrame {
        /// The node.
        id: NodeId,
    },
}

impl ExpandError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::NotScalable { .. } => "not-scalable",
            Self::Count(CountError::TooFew { .. }) => "too-few-nodes",
            Self::Count(CountError::NoGroupTakesTheRest { .. }) => "no-group-takes-the-rest",
            Self::Settings { .. } => "node-settings",
            Self::OutOfFrame { .. } => "out-of-frame",
        }
    }
}

/// The members of each group in a run of `count` nodes with `explicit` `[[nodes]]`.
pub(super) fn member_counts(
    explicit: usize,
    groups: &NonEmpty<Group>,
    count: NodeCount,
) -> Result<Vec<usize>, CountError> {
    let fixed: usize = groups
        .iter()
        .map(|g| match g.count {
            GroupCount::Exactly(n) => usize::from(n.get()),
            GroupCount::Rest => 0,
        })
        .sum();
    let needed = explicit.saturating_add(fixed);
    let total = usize::from(count.get());
    let rest = total
        .checked_sub(needed)
        .ok_or(CountError::TooFew { count, needed })?;
    let sharing = groups
        .iter()
        .filter(|g| g.count == GroupCount::Rest)
        .count();
    let Some(sharing) = NonZeroUsize::new(sharing) else {
        return if rest == 0 {
            Ok(groups
                .iter()
                .map(|g| match g.count {
                    GroupCount::Exactly(n) => usize::from(n.get()),
                    GroupCount::Rest => 0,
                })
                .collect())
        } else {
            Err(CountError::NoGroupTakesTheRest {
                count,
                exact: needed,
            })
        };
    };
    let (share, extra) = (rest / sharing, rest % sharing);
    // `taken` counts at most the groups, and a share is at most the run's size.
    let mut taken = 0_usize;
    Ok(groups
        .iter()
        .map(|g| match g.count {
            GroupCount::Exactly(n) => usize::from(n.get()),
            GroupCount::Rest => {
                taken = taken.saturating_add(1);
                share.saturating_add(usize::from(taken <= extra))
            }
        })
        .collect())
}

/// Where a node of a run comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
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
    pub const fn origin(&self) -> Origin {
        self.origin
    }

    /// How it moves, as the scenario has it.
    #[must_use]
    pub const fn trajectory(&self) -> &Trajectory {
        &self.trajectory
    }

    /// Its movement through the run: where it is at any time (ADR-103).
    #[must_use]
    pub const fn track(&self) -> &Track {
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
    events: Vec<Event>,
    traffic: Vec<Traffic>,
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
    pub const fn bands(&self) -> &Bands {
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
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Its flows, between `[[nodes]]` like the events.
    #[must_use]
    pub fn traffic(&self) -> &[Traffic] {
        &self.traffic
    }

    /// Runs the node's own checks (05 §4) on every node with an image's configuration: what each
    /// node would do with its `node.toml`, band by band.
    pub fn assess<'a>(
        &'a self,
        image: &'a ImageConfig,
    ) -> impl Iterator<Item = (NodeId, Assessment)> + 'a {
        self.nodes.iter().map(|(&id, node)| {
            let assessment = config::assess(&Inputs {
                defaults_toml: &image.defaults_toml,
                node_toml: Some(node.node_toml.as_str()),
                passphrase: Some(CHECK_PASSPHRASE),
                profiles_json: &image.profiles_json,
            });
            (id, assessment)
        })
    }
}

impl Scenario {
    /// The run of `size` nodes, or of [`Self::default_size`].
    ///
    /// # Errors
    /// [`ExpandError`] when the scenario has no groups and a size is given, or the size does not fit
    /// its nodes and groups.
    pub fn expand(&self, size: Option<NodeCount>) -> Result<Run, ExpandError> {
        let mut nodes = BTreeMap::new();
        for (&id, spec) in &self.nodes {
            let node = RunNode {
                origin: Origin::Node,
                trajectory: spec.trajectory.clone(),
                track: spec.trajectory.track(),
                eud: spec.eud,
                node_toml: self.node_toml(&spec.settings, id)?,
            };
            nodes.insert(id, node);
        }
        match &self.size {
            Size::Fixed { count } => {
                if let Some(asked) = size {
                    return Err(ExpandError::NotScalable {
                        asked,
                        nodes: *count,
                    });
                }
            }
            Size::Groups { groups, default } => {
                let counts = member_counts(self.nodes.len(), groups, size.unwrap_or(*default))?;
                let numbers = iter::successors(Some(NonZeroUsize::MIN), |n| n.checked_add(1));
                let members = groups.iter().zip(numbers).zip(counts).flat_map(
                    |((group, number), members)| {
                        (0..members).map(move |member| (group, number, member, members))
                    },
                );
                // A run has at most as many nodes as there are node IDs (NodeCount), so there are
                // enough free IDs for every group member.
                let free = NodeId::all().filter(|id| !self.nodes.contains_key(id));
                for ((group, number, member, members), id) in members.zip(free) {
                    let position = place(group.placement, member, members)
                        .ok_or(ExpandError::OutOfFrame { id })?;
                    let node = RunNode {
                        origin: Origin::Group {
                            group: number,
                            member,
                        },
                        trajectory: Trajectory::Static(position),
                        track: Track::still(position),
                        eud: group.eud,
                        node_toml: self.node_toml(&group.settings, id)?,
                    };
                    nodes.insert(id, node);
                }
            }
        }
        Ok(Run {
            name: self.name.clone(),
            duration: self.duration,
            seed: self.seed,
            bands: self.bands,
            nodes,
            events: self.events.clone(),
            traffic: self.traffic.clone(),
        })
    }

    fn node_toml(&self, settings: &super::Settings, id: NodeId) -> Result<NodeToml, ExpandError> {
        self.settings
            .node_toml(settings, id)
            .map_err(|source| ExpandError::Settings { id, source })
    }
}

/// Member `member` of `members` placed by `placement`; `None` if beyond any finite coordinate.
fn place(placement: Placement, member: usize, members: usize) -> Option<Position> {
    let (start, spacing, height, column, row) = match placement {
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
    // Members are at most 254 (one per node ID): the steps convert to f64 exactly.
    let steps = |n: usize| u32::try_from(n).map_or(f64::INFINITY, f64::from);
    let point = Point {
        x: Meters::try_from(start.x.get() + steps(column) * spacing.get()).ok()?,
        y: Meters::try_from(start.y.get() + steps(row) * spacing.get()).ok()?,
    };
    Some(Position { point, height })
}

/// The smallest c with c² ≥ n, and 1 for n = 0: the side of the smallest square holding n.
fn ceil_sqrt(n: usize) -> NonZeroUsize {
    // c = n qualifies for every n ≥ 1, so the search ends within 1..=n.
    (1..=n)
        .filter_map(NonZeroUsize::new)
        .find(|c| c.checked_mul(*c).is_none_or(|square| square.get() >= n))
        .unwrap_or(NonZeroUsize::MIN)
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
    /// The configuration from its two files' content.
    #[must_use]
    pub const fn new(defaults_toml: String, profiles_json: String) -> Self {
        Self {
            defaults_toml,
            profiles_json,
        }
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
        Ok(Self::new(read("defaults.toml")?, read("profiles.json")?))
    }
}
