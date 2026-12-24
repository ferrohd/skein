// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! How nodes move (08 §2.2, ADR-103). Every trajectory of a run becomes a [`Track`]: timed
//! waypoints with straight-line movement between them, so a node's position at any time is exact
//! and does not depend on how often anything asks for it. Routes are GeoJSON LineStrings
//! (`GeoLine`) placed in the scenario's `LocalFrame`; random waypoint (`walk`) draws its
//! trips from the run's seed (ADR-104).
//!
//! The models are Mininet-WiFi's (ADR-049), not its code: Mininet-WiFi moves nodes in wall-clock
//! ticks and rounds their positions to centimetres.

mod geo;
mod random_waypoint;
mod route;
mod track;

pub(crate) use geo::{GeoPoint, LocalFrame};
pub use random_waypoint::TooManyTrips;
pub(crate) use random_waypoint::{random_place, walk};
pub(crate) use route::{GeoLine, RouteError, RoutePath};
pub use track::Track;

#[cfg(test)]
mod tests;
