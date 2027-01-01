// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The systemd watchdog (07 §8.1, ADR-192 item 1): a ping every half of the unit's `WatchdogSec=`,
//! sent only with the proof that every task runs. A ping that cannot be sent is logged and ends
//! nothing (owner decision of 2027-01-01, #840).

use std::time::Duration;

use skein_common::error::{ErrorChain, HasKind as _};
use tokio::time::Instant;
use tracing::warn;

use crate::Healthy;
use crate::notify::{Notice, Notifier};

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
    /// No watchdog: no ping is ever sent.
    Off,
    /// Every `interval`, the next at `next`, or at no time tokio's clock can tell once it is
    /// beyond it. A ping before a command is still sent then (ADR-192 item 1).
    Every {
        interval: Duration,
        next: Option<Instant>,
    },
}

impl<N: Notifier> Watchdog<N> {
    /// The watchdog of `timeout`, its first ping due at `now`.
    pub(crate) fn new(notifier: N, timeout: WatchdogTimeout, now: Instant) -> Self {
        let schedule = match timeout.interval() {
            Some(interval) => Schedule::Every {
                interval,
                next: Some(now),
            },
            None => Schedule::Off,
        };
        Self { notifier, schedule }
    }

    /// When the next ping is due; none without a watchdog, or once beyond tokio's clock.
    pub(crate) const fn next_due(&self) -> Option<Instant> {
        match self.schedule {
            Schedule::Off => None,
            Schedule::Every { next, .. } => next,
        }
    }

    /// Pings the watchdog at `now`, every task being [`Healthy`], and schedules the next ping an
    /// interval later. A ping before it is due (before a command, ADR-192 item 1) moves it too.
    /// A ping that cannot be sent is logged at warn level and scheduled as a sent one. A transient
    /// failure costs one of the two pings per `WatchdogSec=`, not a restart; a socket that stays
    /// broken is left to systemd's watchdog, which restarts the daemon at `WatchdogSec=` as an exit
    /// would (ADR-192, 07 §8.1).
    pub(crate) fn ping(&mut self, _every_task_runs: Healthy<'_>, now: Instant) -> Pinged {
        let Schedule::Every { interval, .. } = self.schedule else {
            return Pinged::Off;
        };
        let sent = self.notifier.notify(Notice::Watchdog);
        let next = now.checked_add(interval);
        self.schedule = Schedule::Every { interval, next };
        match sent {
            Ok(()) => Pinged::Sent { next },
            Err(error) => {
                warn!(
                    kind = %error.kind(),
                    error = %ErrorChain(&error),
                    "no WATCHDOG=1: systemd's watchdog decides if it recurs"
                );
                Pinged::Unsent { next }
            }
        }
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
    /// It could not be sent, which is logged; the next is due at `next`, as after a sent one. The
    /// loop goes on: systemd's watchdog restarts the daemon if the pings stay unsent.
    Unsent {
        /// When the next ping is due.
        next: Option<Instant>,
    },
    /// No watchdog: nothing to send.
    Off,
}

#[cfg(test)]
mod tests;
