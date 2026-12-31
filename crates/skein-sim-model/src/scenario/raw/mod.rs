// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The scenario file as serde reads it (08 §2.4, ADR-091): the whole file, its nodes and groups
//! here, an `[[events]]` table in [`events`] and a `[[traffic]]` table in [`traffic`]. Values check
//! themselves while they are read, each with its own serde form if it has one (as `Eud`); what needs
//! more than one value (unique node IDs, sizes, route files) keeps its span for the checks in
//! `super`. Nothing here leaves `super`: the parse, the events and the traffic turn it into the
//! domain types.

use serde::Deserialize;
use skein_common::identity::NodeId;
use toml::Spanned;

use super::model::{Eud, GroupCount, Placement};
use super::settings::Settings;
use super::targets::{GroupName, NodeRef, SenderRef};
use super::values::{NodeCount, RouteFile, ScenarioName};
use crate::geo::{Area, GeoPoint, Point};
use crate::ids::Seed;
use crate::propagation::PropagationModel;
use crate::units::{
    Height, Interval, PathLossExponent, PositiveSeconds, Seconds, Shadowing, Speed,
};
use asserts::RawAssert;
use events::RawEvent;
use traffic::RawTraffic;

pub(super) mod asserts;
pub(super) mod events;
pub(super) mod traffic;

/// The whole file.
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
    pub(super) events: Vec<Spanned<RawEvent<NodeRef>>>,
    #[serde(default)]
    pub(super) traffic: Vec<Spanned<RawTraffic<NodeRef, SenderRef>>>,
    /// `[[assert]]` (ADR-127).
    #[serde(default, rename = "assert")]
    pub(super) asserts: Vec<Spanned<RawAssert<NodeRef>>>,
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
        file: RouteFile,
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

/// `[[groups]]`: nodes placed by a pattern, numbered with the lowest free IDs; a name, if tables
/// name its members (ADR-195).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Group {
    pub(super) name: Option<Spanned<GroupName>>,
    pub(super) count: GroupCount,
    pub(super) placement: Placement,
    pub(super) mobility: Option<Mobility>,
    pub(super) eud: Option<Eud>,
    #[serde(default)]
    pub(super) settings: Settings,
}
