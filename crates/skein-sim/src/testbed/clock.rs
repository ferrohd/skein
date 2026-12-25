// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's clock as the recorders read it: tokio's, from the run's t = 0 each is given, and the
//! ticks of their periodic work.

use std::time::Duration;

use tokio::time::{Instant, Interval, MissedTickBehavior};

/// The run's time now: the time since its t = 0, `start`.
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
mod tests {
    use skein_common::testing::secs;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_late_tick_puts_the_next_off_by_as_much() {
        let start = Instant::now();
        let mut ticks = ticks(start + secs(1.0), secs(1.0));
        tokio::time::sleep(secs(2.5)).await;
        assert_eq!(
            ticks.tick().await,
            start + secs(1.0),
            "the late tick, at once"
        );
        assert_eq!(since(start), secs(2.5));
        ticks.tick().await;
        assert_eq!(since(start), secs(3.5), "a period after the late one");
    }
}
