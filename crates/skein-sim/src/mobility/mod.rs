// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! How nodes move (08 §2.2, ADR-103). Every trajectory of a run becomes a [`Track`]: timed
//! waypoints with straight-line movement between them, so a node's position at any time is exact
//! and does not depend on how often anything asks for it. Routes are GeoJSON LineStrings
//! ([`GeoLine`]) placed in the scenario's [`LocalFrame`]; random waypoint ([`walk`]) draws its
//! trips from the run's seed (ADR-104).
//!
//! The models are Mininet-WiFi's (ADR-049), not its code: Mininet-WiFi moves nodes in wall-clock
//! ticks and rounds their positions to centimetres.

mod geo;
mod random_waypoint;
mod route;
mod track;

pub use geo::{GeoPoint, LocalFrame};
pub use random_waypoint::{MAX_TRIPS, TooManyTrips, random_place, walk};
pub use route::{GeoLine, NotGeoJson, RouteError, RoutePath, Shape};
pub use track::{Track, Waypoint};

#[cfg(test)]
mod tests;
