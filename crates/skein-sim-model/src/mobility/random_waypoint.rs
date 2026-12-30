// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Random waypoint (Johnson & Maltz 1996), as Mininet-WiFi has it (ADR-104), as trips on a track.
//!
//! From its start, a node goes in a straight line to a destination uniform in its area, at a speed
//! uniform in its speed interval, then pauses for a time uniform in its pause interval, and again,
//! until the run ends. Each trip draws four uniforms from the node's stream, always in this order
//! and always all four: east, north, speed, pause. Times are rounded to the nanosecond, ties to
//! even; `tools/mobility-reference` computes the same trips operation by operation.
//!
//! What the model does (08 §2.2):
//! - **Speed:** the time-averaged speed is (max − min) / ln(max / min), below the interval's middle,
//!   as slow trips last longer (Yoon, Liu & Noble 2003). With a minimum of 0 it would decay to 0;
//!   speeds are above 0.
//! - **Density:** nodes spend more time near the middle of the area than near its edges
//!   (Bettstetter, Resta & Santi 2003).
//! - **Start:** nodes leave their placements at t = 0, so the first trips are not yet in the
//!   model's long-run distribution.

use std::time::Duration;

use skein_common::identity::NodeId;
use thiserror::Error;

use super::route::ground_distance;
use super::track::{KMH_PER_MPS, Track, Waypoint, seconds};
use crate::geo::{Area, Position};
use crate::ids::Seed;
use crate::random::{Purpose, Stream};
use crate::units::{Height, Interval, Speed, lerp};

/// The most trips one node's random waypoint may make in a run (ADR-104): a resource limit, far
/// above any realistic walk, so absurd speeds cannot exhaust memory. 100 000 trips are 200 000
/// waypoints of 40 bytes, 8 MB.
pub(crate) const MAX_TRIPS: usize = 100_000;

/// A random waypoint that needs more than `MAX_TRIPS` trips before the run ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error(
    "its random waypoint needs more than {MAX_TRIPS} trips before the run ends: a larger area or lower speeds"
)]
pub struct TooManyTrips;

/// Random waypoint's parameters (Johnson & Maltz 1996, as Mininet-WiFi's; ADR-104). Each trip goes
/// in a straight line to a destination uniform in `area`, at a speed uniform in `speed`, then
/// pauses for a time uniform in `pause`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RandomWaypoint {
    /// Where destinations are.
    pub(crate) area: Area,
    /// The speeds of the trips.
    pub(crate) speed: Interval<Speed>,
    /// The pauses after each trip.
    pub(crate) pause: Interval<Duration>,
}

/// Node `node`'s random place in `area` in the run of `seed` (ADR-104): east, then north, from its
/// stream of purpose `placement`.
#[must_use]
pub(crate) fn random_place(area: &Area, height: Height, seed: Seed, node: NodeId) -> Position {
    let mut stream = Stream::new(seed, Purpose::Placement(node));
    let east = stream.uniform();
    let north = stream.uniform();
    Position {
        point: area.at(east, north),
        height,
    }
}

/// The track of random waypoint `model` from `start`, drawn from `stream`, until `until`.
///
/// # Errors
/// [`TooManyTrips`] when it needs more than [`MAX_TRIPS`] trips.
pub(crate) fn walk(
    start: Position,
    model: &RandomWaypoint,
    mut stream: Stream,
    until: Duration,
) -> Result<Track, TooManyTrips> {
    let mut track = Track::still(start);
    let (mut here, mut now) = (start.point, Duration::ZERO);
    let (pause_low, pause_high) = (
        model.pause.low().as_secs_f64(),
        model.pause.high().as_secs_f64(),
    );
    let mut trips = 0_usize;
    while now < until {
        if trips == MAX_TRIPS {
            return Err(TooManyTrips);
        }
        trips = trips.saturating_add(1);
        let east = stream.uniform();
        let north = stream.uniform();
        let speed = stream.uniform();
        let pause = stream.uniform();
        let to = model.area.at(east, north);
        let kmh = model.speed.low().lerp(model.speed.high(), speed).get();
        let arrival = now.saturating_add(seconds(ground_distance(here, to) / (kmh / KMH_PER_MPS)));
        let there = Position {
            point: to,
            height: start.height,
        };
        track.push(Waypoint {
            at: arrival,
            position: there,
        });
        now = arrival.saturating_add(seconds(lerp(pause_low, pause_high, pause)));
        track.push(Waypoint {
            at: now,
            position: there,
        });
        here = to;
    }
    Ok(track)
}

#[cfg(test)]
mod tests;
