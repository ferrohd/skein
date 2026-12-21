// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a scenario is made of: propagation per band, trajectories, placements, EUDs.

use std::fmt;
use std::num::NonZeroU8;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use serde::de::{self, Deserializer, Unexpected, Visitor};
use skein_common::config::NodeId;
use skein_common::name::{TextForm, UnknownName};
use skein_common::regulatory::{Band, PerBand};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use super::values::{
    Area, Distance, Height, Interval, NodeCount, PathLossExponent, Point, Seed, Shadowing, Spacing,
    Speed,
};
use crate::mobility::{RoutePath, TooManyTrips, Track, walk};
use crate::random::{Purpose, Stream};

/// The propagation of each band in 08 §2.2: placeholders until the x86 RF bench calibrates them
/// (HW-M2). Path-loss exponents 3.0 and 3.3; shadowing 6 and 8 dB.
const PLACEHOLDERS: PerBand<Propagation> = PerBand::new(
    Propagation::LogNormalShadowing {
        exponent: PathLossExponent::constant(3.0),
        shadowing: Shadowing::constant(6.0),
    },
    Propagation::LogNormalShadowing {
        exponent: PathLossExponent::constant(3.3),
        shadowing: Shadowing::constant(8.0),
    },
);

/// How a band's signal fades with distance. S2.07 computes the SNR from it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Propagation {
    /// Log-distance path loss with a Gaussian shadowing term (ported from Mininet-WiFi, ADR-049).
    LogNormalShadowing {
        /// Path-loss exponent.
        exponent: PathLossExponent,
        /// Standard deviation of the shadowing, dB.
        shadowing: Shadowing,
    },
}

impl Propagation {
    /// 08 §2.2's placeholder for `band`.
    #[must_use]
    pub const fn placeholder(band: Band) -> Self {
        *PLACEHOLDERS.get(band)
    }

    /// The placeholder of `band` with the parts a scenario sets replaced.
    pub(super) fn with(
        band: Band,
        model: Option<PropagationModel>,
        exponent: Option<PathLossExponent>,
        shadowing: Option<Shadowing>,
    ) -> Self {
        match (
            model.unwrap_or(PropagationModel::LogNormalShadowing),
            Self::placeholder(band),
        ) {
            (
                PropagationModel::LogNormalShadowing,
                Self::LogNormalShadowing {
                    exponent: e,
                    shadowing: s,
                },
            ) => Self::LogNormalShadowing {
                exponent: exponent.unwrap_or(e),
                shadowing: shadowing.unwrap_or(s),
            },
        }
    }
}

/// A propagation model by name (`[bands.<band>] model`). The text form is the name in a scenario.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Deserialize, Display, EnumString, IntoStaticStr, VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[serde(try_from = "String")]
pub(super) enum PropagationModel {
    /// [`Propagation::LogNormalShadowing`].
    #[strum(to_string = "log_normal_shadowing")]
    LogNormalShadowing,
}

impl TextForm for PropagationModel {
    const WHAT: &'static str = "propagation model";
}

impl TryFrom<String> for PropagationModel {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// The propagation of each band.
pub type Bands = PerBand<Propagation>;

/// Where a node stands: a point and the antenna's height above ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    /// The point in the scenario's frame.
    pub point: Point,
    /// Antenna height above ground.
    pub height: Height,
}

impl Position {
    /// The position a `fraction` (0–1) of the way from `self` to `to`, on the straight line.
    #[must_use]
    pub fn lerp(self, to: Self, fraction: f64) -> Self {
        Self {
            point: Point {
                x: self.point.x.lerp(to.point.x, fraction),
                y: self.point.y.lerp(to.point.y, fraction),
            },
            height: self.height.lerp(to.height, fraction),
        }
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.point, self.height)
    }
}

/// How a node moves. Random waypoint arrives with S2.06b.
#[derive(Debug, Clone, PartialEq)]
pub enum Trajectory {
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
    /// [`TooManyTrips`] when a random waypoint needs more trips than [`crate::mobility::MAX_TRIPS`]
    /// before `until`.
    pub fn track(&self, node: NodeId, seed: Seed, until: Duration) -> Result<Track, TooManyTrips> {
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

/// Random waypoint's parameters (Johnson & Maltz 1996, as Mininet-WiFi's; ADR-104). Each trip goes
/// in a straight line to a destination uniform in `area`, at a speed uniform in `speed`, then
/// pauses for a time uniform in `pause`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RandomWaypoint {
    /// Where destinations are.
    pub area: Area,
    /// The speeds of the trips.
    pub speed: Interval<Speed>,
    /// The pauses after each trip.
    pub pause: Interval<Duration>,
}

/// How a group's members move from their placements.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mobility {
    /// Random waypoint.
    RandomWaypoint(RandomWaypoint),
}

/// A route a node drives (08 §2.4, ADR-103): from a GeoJSON file, in the scenario's local frame.
/// The node waits at its first point until `offset`, drives it at constant speed, and stops at its
/// last point.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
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
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Its points in the scenario's local frame.
    #[must_use]
    pub const fn path(&self) -> &RoutePath {
        &self.path
    }

    /// Its length along the ground.
    #[must_use]
    pub fn length(&self) -> Distance {
        self.path.length()
    }

    /// The speed along the route.
    #[must_use]
    pub const fn speed(&self) -> Speed {
        self.speed
    }

    /// When the node starts along the route, from the start of the run.
    #[must_use]
    pub const fn offset(&self) -> Duration {
        self.offset
    }

    /// The antenna's height above the ground, all along.
    #[must_use]
    pub const fn height(&self) -> Height {
        self.height
    }

    /// Its movement through a run.
    #[must_use]
    pub fn track(&self) -> Track {
        Track::along(&self.path, self.height, self.speed, self.offset)
    }
}

/// How a group places its nodes: member k (from 0, in ID order) at a point of the pattern, or each
/// at random.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Placement {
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
pub enum GroupCount {
    /// Always this many: no more than a run can have.
    Exactly(NodeCount),
    /// A share of the nodes of the run left after the fixed ones (`"rest"`): the groups that take
    /// the rest split it evenly, earlier groups taking one more where it does not divide.
    Rest,
}

impl<'de> Deserialize<'de> for GroupCount {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CountVisitor;

        impl Visitor<'_> for CountVisitor {
            type Value = GroupCount;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                // One node per node ID (04 §9), as `NodeCount`.
                write!(f, "1–{} nodes, or \"rest\"", NodeId::all().count())
            }

            fn visit_i64<E: de::Error>(self, n: i64) -> Result<GroupCount, E> {
                NodeCount::try_from(n)
                    .ok()
                    .map(GroupCount::Exactly)
                    .ok_or_else(|| E::invalid_value(Unexpected::Signed(n), &self))
            }

            fn visit_str<E: de::Error>(self, s: &str) -> Result<GroupCount, E> {
                match s {
                    "rest" => Ok(GroupCount::Rest),
                    _ => Err(E::invalid_value(Unexpected::Str(s), &self)),
                }
            }
        }

        deserializer.deserialize_any(CountVisitor)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_placeholders_are_those_of_08_section_2_2() {
        let expected = [(Band::Mesh24, 3.0, 6.0), (Band::Mesh5, 3.3, 8.0)];
        for (band, exponent, shadowing) in expected {
            let Propagation::LogNormalShadowing {
                exponent: e,
                shadowing: s,
            } = Propagation::placeholder(band);
            assert_eq!((e.get(), s.get()), (exponent, shadowing), "{band:?}");
        }
    }
}
