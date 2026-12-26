// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A node's movement through a run (ADR-103): waypoints at strictly increasing times, with
//! straight-line movement at constant speed between two waypoints. Before its first waypoint a
//! node is at the first, after its last at the last. BonnMotion's movement files and ns-3's
//! `WaypointMobilityModel` describe movement the same way.

use std::time::Duration;

use skein_common::non_empty::NonEmpty;

use super::route::{RoutePath, ground_distance};
use crate::geo::Position;
use crate::units::{Height, Speed};

/// Kilometres per hour in one metre per second (exact).
pub(super) const KMH_PER_MPS: f64 = 3.6;

/// Where a node is at one time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Waypoint {
    /// When, from the start of the run.
    pub(crate) at: Duration,
    /// Where.
    pub(crate) position: Position,
}

/// A node's movement through a run.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    waypoints: NonEmpty<Waypoint>,
}

impl Track {
    /// Standing at `position` for the whole run.
    #[must_use]
    pub(crate) fn still(position: Position) -> Self {
        Self {
            waypoints: NonEmpty::new(Waypoint {
                at: Duration::ZERO,
                position,
            }),
        }
    }

    /// Along `path` at `speed`, at `height`: at its first point until `start`, then driving it at
    /// constant speed, then at its last point.
    #[must_use]
    pub(crate) fn along(path: &RoutePath, height: Height, speed: Speed, start: Duration) -> Self {
        let mps = speed.get() / KMH_PER_MPS;
        let at = |point| Position { point, height };
        let mut track = Self {
            waypoints: NonEmpty::new(Waypoint {
                at: start,
                position: at(path.start()),
            }),
        };
        let (mut previous, mut travelled) = (path.start(), 0.0);
        for &point in path.rest() {
            travelled += ground_distance(previous, point);
            previous = point;
            track.push(Waypoint {
                at: start.saturating_add(seconds(travelled / mps)),
                position: at(point),
            });
        }
        track
    }

    /// Adds `next` after the last waypoint. One at the last one's time (to the nanosecond,
    /// `Duration`'s resolution) moves the last waypoint to its position instead: a node covers at
    /// most micrometres in a nanosecond.
    pub(super) fn push(&mut self, next: Waypoint) {
        let last = self.waypoints.last_mut();
        if next.at > last.at {
            self.waypoints.push(next);
        } else {
            last.position = next.position;
        }
    }

    skein_common::getters! {
        /// Its waypoints, in time order.
        #[cfg(test)]
        pub(crate) fn waypoints(&self) -> &[Waypoint] = &self.waypoints;
    }

    /// When the node stops for the rest of the run: its last waypoint's time.
    #[must_use]
    pub fn end(&self) -> Duration {
        self.waypoints.last().at
    }

    /// Where the node is at `t` from the start of the run.
    #[must_use]
    pub(crate) fn position_at(&self, t: Duration) -> Position {
        // The waypoints at or before `t`.
        let reached = self.waypoints.partition_point(|w| w.at <= t);
        let Some(from) = reached.checked_sub(1).and_then(|i| self.waypoints.get(i)) else {
            return self.waypoints.first().position;
        };
        let Some(to) = self.waypoints.get(reached) else {
            return from.position;
        };
        // `to` is later than `from`: the times strictly increase.
        let fraction = t
            .saturating_sub(from.at)
            .div_duration_f64(to.at.saturating_sub(from.at));
        from.position.lerp(to.position, fraction)
    }
}

/// `secs` seconds, to the nearest nanosecond (ties to even), at most `Duration::MAX`: a trip too
/// long or too slow to end in any run.
pub(super) fn seconds(secs: f64) -> Duration {
    Duration::try_from_secs_f64(secs).unwrap_or(Duration::MAX)
}
