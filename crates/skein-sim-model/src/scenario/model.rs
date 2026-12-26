// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a scenario is made of: trajectories, placements, EUDs.

use std::fmt;
use std::num::NonZeroU8;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde::de::Deserializer;
use skein_common::identity::NodeId;

use super::values::{IntOr, IntOrKeyword, NodeCount};
use crate::geo::{Area, Point, Position};
use crate::ids::Seed;
use crate::mobility::{RandomWaypoint, RoutePath, TooManyTrips, Track, walk};
use crate::random::{Purpose, Stream};
use crate::units::{Distance, Height, Spacing, Speed};

/// How a node moves. Random waypoint arrives with S2.06b.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Trajectory {
    /// Standing still.
    Static(Position),
    /// Driving a route.
    Route(Route),
    /// Random waypoint from `start` (ADR-104), with the antenna at `start`'s height all along.
    RandomWaypoint {
        /// Where it is at t = 0, leaving at once for its first destination.
        start: Position,
        /// Its area, speeds and pauses.
        model: RandomWaypoint,
    },
}

impl Trajectory {
    /// Its movement through a run of `seed` until `until`, as node `node` (ADR-103, ADR-104).
    ///
    /// # Errors
    /// [`TooManyTrips`] when a random waypoint needs more trips than `MAX_TRIPS` before `until`.
    pub(crate) fn track(
        &self,
        node: NodeId,
        seed: Seed,
        until: Duration,
    ) -> Result<Track, TooManyTrips> {
        match self {
            Self::Static(position) => Ok(Track::still(*position)),
            Self::Route(route) => Ok(route.track()),
            Self::RandomWaypoint { start, model } => walk(
                *start,
                model,
                Stream::new(seed, Purpose::Mobility(node)),
                until,
            ),
        }
    }
}

impl fmt::Display for Trajectory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Static(position) => write!(f, "static {position}"),
            Self::Route(route) => write!(
                f,
                "route {}: {:.2} km at {} from {} s, ends at {:.1} s, at {}",
                route.file().display(),
                route.length().get() / 1000.0,
                route.speed(),
                route.offset().as_secs_f64(),
                route.track().end().as_secs_f64(),
                route.height()
            ),
            Self::RandomWaypoint { start, model } => write!(
                f,
                "random waypoint from {start} in {}, {}–{} km/h, pauses {}–{} s",
                model.area,
                model.speed.low().get(),
                model.speed.high().get(),
                model.pause.low().as_secs_f64(),
                model.pause.high().as_secs_f64()
            ),
        }
    }
}

/// How a group's members move from their placements.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Mobility {
    /// Random waypoint.
    RandomWaypoint(RandomWaypoint),
}

/// A route a node drives (08 §2.4, ADR-103): from a GeoJSON file, in the scenario's local frame.
/// The node waits at its first point until `offset`, drives it at constant speed, and stops at its
/// last point.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Route {
    file: PathBuf,
    path: RoutePath,
    speed: Speed,
    offset: Duration,
    height: Height,
}

impl Route {
    pub(super) const fn new(
        file: PathBuf,
        path: RoutePath,
        speed: Speed,
        offset: Duration,
        height: Height,
    ) -> Self {
        Self {
            file,
            path,
            speed,
            offset,
            height,
        }
    }

    /// The route file, resolved against the scenario file's directory.
    #[must_use]
    pub(crate) fn file(&self) -> &Path {
        &self.file
    }

    /// Its length along the ground.
    #[must_use]
    pub(crate) fn length(&self) -> Distance {
        self.path.length()
    }

    /// The speed along the route.
    #[must_use]
    pub(crate) const fn speed(&self) -> Speed {
        self.speed
    }

    /// When the node starts along the route, from the start of the run.
    #[must_use]
    pub(crate) const fn offset(&self) -> Duration {
        self.offset
    }

    /// The antenna's height above the ground, all along.
    #[must_use]
    pub(crate) const fn height(&self) -> Height {
        self.height
    }

    /// Its movement through a run.
    #[must_use]
    pub(crate) fn track(&self) -> Track {
        Track::along(&self.path, self.height, self.speed, self.offset)
    }
}

/// How a group places its nodes: member k (from 0, in ID order) at a point of the pattern, or each
/// at random.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Placement {
    /// In a line eastwards: member k at `start` + k × `spacing` east.
    Chain {
        /// Where member 0 stands.
        start: Point,
        /// Distance between neighbours.
        #[serde(rename = "spacing_m")]
        spacing: Spacing,
        /// Antenna height of every member.
        #[serde(rename = "height_m")]
        height: Height,
    },
    /// In rows eastwards, rows stacked northwards: member k at column k mod `columns`, row
    /// k div `columns`.
    Grid {
        /// Where member 0 stands.
        origin: Point,
        /// Distance between neighbours in a row and between rows.
        #[serde(rename = "spacing_m")]
        spacing: Spacing,
        /// Members per row; when not given, the smallest square that holds the group's members of
        /// the run (⌈√members⌉).
        columns: Option<NonZeroU8>,
        /// Antenna height of every member.
        #[serde(rename = "height_m")]
        height: Height,
    },
    /// Each member at a place uniform in `area`, independent of the others (ADR-104), from the
    /// run's seed and its node ID.
    Random {
        /// Where members stand.
        area: Area,
        /// Antenna height of every member.
        #[serde(rename = "height_m")]
        height: Height,
    },
}

/// How many nodes a group has in a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupCount {
    /// Always this many: no more than a run can have.
    Exactly(NodeCount),
    /// A share of the nodes of the run left after the fixed ones (`"rest"`): the groups that take
    /// the rest split it evenly, earlier groups taking one more where it does not divide.
    Rest,
}

impl IntOrKeyword for GroupCount {
    const KEYWORD: &'static str = "rest";
    const OF_KEYWORD: Self = Self::Rest;

    fn of_integer(n: i64) -> Option<Self> {
        NodeCount::try_from(n).ok().map(Self::Exactly)
    }

    fn integers(f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}–{} nodes",
            NodeCount::RANGE.start(),
            NodeCount::RANGE.end()
        )
    }
}

impl<'de> Deserialize<'de> for GroupCount {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(IntOr::new())
    }
}

/// The end-user device attached to a node's EUD port: a network namespace in the simulator
/// (08 §2.1). `eud = { attached = …, igmp = … }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(from = "RawEud")]
pub struct Eud {
    /// Whether it is plugged in when the run starts.
    pub link: EudLink,
    /// Whether it joins multicast groups.
    pub igmp: Igmp,
}

/// Whether an EUD is plugged in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EudLink {
    /// Plugged in.
    Attached,
    /// Not plugged in.
    Detached,
}

impl fmt::Display for EudLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Attached => "attached",
            Self::Detached => "detached",
        })
    }
}

/// Whether an EUD sends IGMP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Igmp {
    /// It joins the groups it listens to, as an EUD normally does.
    Joins,
    /// It never sends IGMP: the optional mode of 08 §2.1 (T22).
    Never,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEud {
    attached: bool,
    /// Sending IGMP is the normal case; "never" is the optional mode of 08 §2.1.
    #[serde(default = "sends_igmp")]
    igmp: bool,
}

const fn sends_igmp() -> bool {
    true
}

impl From<RawEud> for Eud {
    fn from(raw: RawEud) -> Self {
        Self {
            link: if raw.attached {
                EudLink::Attached
            } else {
                EudLink::Detached
            },
            igmp: if raw.igmp { Igmp::Joins } else { Igmp::Never },
        }
    }
}
