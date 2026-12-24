// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The scenario file as serde reads it (08 §2.4, ADR-091). Values check themselves while they are
//! read; what needs more than one value (unique node IDs, sizes, route files) keeps its span for the
//! checks in `super`. Nothing here leaves the module: `super` turns it into the domain types.

use serde::Deserialize;
use skein_common::config::NodeId;
use toml::Spanned;

use super::events::RawEvent;
use super::model::{Eud, GroupCount, Placement};
use super::settings::Settings;
use super::traffic::RawTraffic;
use super::values::{NodeCount, ScenarioName};
use crate::geo::{Area, GeoPoint, Point};
use crate::ids::Seed;
use crate::propagation::PropagationModel;
use crate::units::{
    Height, Interval, PathLossExponent, PositiveSeconds, Seconds, Shadowing, Speed,
};

/// The whole file. `[[assert]]` arrives with S2.13; until then it is an unknown key.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Scenario {
    pub(super) name: ScenarioName,
    pub(super) duration_s: PositiveSeconds,
    pub(super) seed: Seed,
    pub(super) node_count: Option<Spanned<NodeCount>>,
    /// Where the local frame's (0, 0) is on the map; routes need it.
    pub(super) geo_origin: Option<GeoPoint>,
    #[serde(default)]
    pub(super) settings: Settings,
    #[serde(default)]
    pub(super) bands: Bands,
    #[serde(default)]
    pub(super) nodes: Vec<Node>,
    #[serde(default)]
    pub(super) groups: Vec<Spanned<Group>>,
    #[serde(default)]
    pub(super) events: Vec<Spanned<RawEvent>>,
    #[serde(default)]
    pub(super) traffic: Vec<Spanned<RawTraffic>>,
}

/// `[bands]`: each band's propagation, every key optional (08 §2.2 placeholders otherwise).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Bands {
    pub(super) mesh24: Option<Propagation>,
    pub(super) mesh5: Option<Propagation>,
}

/// `[bands.<band>]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Propagation {
    pub(super) model: Option<PropagationModel>,
    pub(super) pathloss_exponent: Option<PathLossExponent>,
    pub(super) shadowing_db: Option<Shadowing>,
}

/// `[[nodes]]`: a node with a fixed ID.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Node {
    pub(super) id: Spanned<NodeId>,
    pub(super) trajectory: Spanned<Trajectory>,
    pub(super) eud: Option<Eud>,
    #[serde(default)]
    pub(super) settings: Settings,
}

/// A node's `trajectory`.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Trajectory {
    /// Standing at `pos`.
    Static { pos: Point, height_m: Height },
    /// Driving a GeoJSON route, resolved against the scenario file's directory, with the antenna at
    /// `height_m` all along.
    Route {
        file: String,
        speed_kmh: Speed,
        #[serde(default = "zero_seconds")]
        offset_s: Seconds,
        height_m: Height,
    },
    /// Random waypoint from `pos` (ADR-104).
    RandomWaypoint {
        pos: Point,
        height_m: Height,
        area: Area,
        speed_kmh: Interval<Speed>,
        pause_s: Interval<Seconds>,
    },
}

/// A group's `mobility`: how its members move from their placements.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Mobility {
    /// Random waypoint (ADR-104).
    RandomWaypoint {
        area: Area,
        speed_kmh: Interval<Speed>,
        pause_s: Interval<Seconds>,
    },
}

/// `offset_s` when not given: the route starts at its first point.
const fn zero_seconds() -> Seconds {
    Seconds::ZERO
}

/// `[[groups]]`: nodes placed by a pattern, numbered with the lowest free IDs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Group {
    pub(super) count: GroupCount,
    pub(super) placement: Placement,
    pub(super) mobility: Option<Mobility>,
    pub(super) eud: Option<Eud>,
    #[serde(default)]
    pub(super) settings: Settings,
}
