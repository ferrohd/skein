// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's clock as the recorders read it: tokio's, from the run's t = 0 each is given, and the
//! ticks of their periodic work; the setup times its steps by it too (ADR-223).

use std::time::Duration;

use tokio::time::{Instant, Interval, MissedTickBehavior};

/// The run's time now: the time since its t = 0, `start`; or since any other instant, as a step's
/// start.
pub(super) fn since(start: Instant) -> Duration {
    Instant::now().saturating_duration_since(start)
}

/// Ticks at `first`, then every `period`, which is above 0. A tick that comes late puts the ones
/// after it off by as much ([`MissedTickBehavior::Delay`]): those it missed are not made up for in
/// a burst.
pub(super) fn ticks(first: Instant, period: Duration) -> Interval {
    let mut ticks = tokio::time::interval_at(first, period);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    ticks
}

#[cfg(test)]
mod tests;
