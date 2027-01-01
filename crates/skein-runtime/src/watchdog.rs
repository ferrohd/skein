// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The systemd watchdog (07 §8.1, ADR-192 item 1): a ping every half of the unit's `WatchdogSec=`,
//! sent only with the proof that every task runs.

use std::time::Duration;

use tokio::time::Instant;

use crate::Healthy;
use crate::notify::{Notice, Notifier, NotifyError};

/// The unit's watchdog timeout, `WatchdogSec=`, as systemd passes it (`$WATCHDOG_USEC`): none, or
/// one longer than zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WatchdogTimeout(Option<Duration>);

impl WatchdogTimeout {
    /// No watchdog: a daemon run by hand, or a unit without `WatchdogSec=`.
    pub const OFF: Self = Self(None);

    /// The timeout systemd gave this process, if it is for this process (`sd_watchdog_enabled(3)`:
    /// `$WATCHDOG_USEC`, and `$WATCHDOG_PID` when set).
    #[must_use]
    pub fn from_env() -> Self {
        Self::from(sd_notify::watchdog_enabled())
    }

    /// How often the watchdog is pinged: half the timeout, as `sd_watchdog_enabled(3)` advises
    /// (ADR-192 item 1), or none.
    #[must_use]
    pub fn interval(self) -> Option<Duration> {
        self.0.and_then(|timeout| timeout.checked_div(2))
    }
}

impl From<Option<Duration>> for WatchdogTimeout {
    /// A timeout of zero is none: systemd's own reading of `WATCHDOG_USEC=0`.
    fn from(timeout: Option<Duration>) -> Self {
        Self(timeout.filter(|t| !t.is_zero()))
    }
}

/// The watchdog's pings: when the next one is due, and each one sent with the proof that every task
/// runs, so none is sent once a task has ended (ADR-192 item 1).
#[derive(Debug)]
pub(crate) struct Watchdog<N> {
    notifier: N,
    schedule: Schedule,
}

/// When the watchdog wants its next ping.
#[derive(Debug, Clone, Copy)]
enum Schedule {
    /// Never: no watchdog, or a next ping beyond tokio's clock.
    Off,
    /// Every `interval`, the next at `next`.
    Every { interval: Duration, next: Instant },
}

impl<N: Notifier> Watchdog<N> {
    /// The watchdog of `timeout`, its first ping due at `now`.
    pub(crate) fn new(notifier: N, timeout: WatchdogTimeout, now: Instant) -> Self {
        let schedule = match timeout.interval() {
            Some(interval) => Schedule::Every {
                interval,
                next: now,
            },
            None => Schedule::Off,
        };
        Self { notifier, schedule }
    }

    /// When the next ping is due; none without a watchdog.
    pub(crate) const fn next_due(&self) -> Option<Instant> {
        match self.schedule {
            Schedule::Off => None,
            Schedule::Every { next, .. } => Some(next),
        }
    }

    /// Pings the watchdog at `now`, every task being [`Healthy`], and schedules the next ping an
    /// interval later. A ping before it is due (before a command, ADR-192 item 1) moves it too.
    pub(crate) fn ping(
        &mut self,
        _every_task_runs: Healthy<'_>,
        now: Instant,
    ) -> Result<Pinged, NotifyError> {
        let Schedule::Every { interval, .. } = self.schedule else {
            return Ok(Pinged::Off);
        };
        self.notifier.notify(Notice::Watchdog)?;
        self.schedule = match now.checked_add(interval) {
            Some(next) => Schedule::Every { interval, next },
            None => Schedule::Off,
        };
        Ok(Pinged::Sent {
            next: self.next_due(),
        })
    }

    /// The notifier, for the daemon's other notices.
    pub(crate) const fn notifier(&self) -> &N {
        &self.notifier
    }
}

/// What a ping did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Pinged {
    /// It was sent; the next is due at `next`, or never once beyond tokio's clock.
    Sent {
        /// When the next ping is due.
        next: Option<Instant>,
    },
    /// No watchdog: nothing to send.
    Off,
}

#[cfg(test)]
mod tests;
