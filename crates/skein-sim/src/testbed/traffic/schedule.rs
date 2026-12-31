// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! When a flow's datagrams, or a capped stream's chunks, go out (ADR-110): the n-th, from 0, n
//! intervals after the flow or the connection starts. Each send takes its time from this schedule,
//! not from the send before it, so one late send delays no later one, and a rate holds on average
//! whatever the timer's granularity: those due while a send was late go out at once.
//!
//! A [`Schedule`]'s interval is above 0, whatever made it, so its sends never all fall due at
//! once. A [`Deadline`] is an instant on the run's clock, or never: a time past any instant
//! tokio's clock reaches, as a window that lasts until the run's end has.

use std::future::{self, Future};
use std::num::NonZeroU16;
use std::time::Duration;

use skein_sim_model::units::{PositiveSeconds, Rate};
use tokio::time::{Instant, sleep_until, timeout_at};

/// Nanoseconds in a second.
const NANOS_PER_SECOND: f64 = 1e9;
/// Bits in a megabit (a rate's unit, [`Rate`]).
const BITS_PER_MEGABIT: f64 = 1e6;
/// Bits in a byte.
const BITS_PER_BYTE: f64 = 8.0;

/// When something is due: at an instant, or never. `Never` comes after every instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Deadline {
    /// At this instant.
    At(Instant),
    /// Never: past any instant.
    Never,
}

impl Deadline {
    /// `after` past `start`; never, if that is past any instant.
    pub(super) fn after(start: Instant, after: Duration) -> Self {
        start.checked_add(after).map_or(Self::Never, Self::At)
    }

    /// Whether `now` is at it or past it.
    pub(super) fn has_come(self, now: Instant) -> bool {
        match self {
            Self::At(at) => now >= at,
            Self::Never => false,
        }
    }

    /// Waits until it comes; for ever if it never does.
    pub(super) async fn reached(self) {
        match self {
            Self::At(at) => sleep_until(at).await,
            Self::Never => future::pending().await,
        }
    }

    /// `future`'s output if it is ready by it; `None` if not.
    pub(super) async fn within<F: Future>(self, future: F) -> Option<F::Output> {
        match self {
            Self::At(at) => timeout_at(at, future).await.ok(),
            Self::Never => Some(future.await),
        }
    }
}

/// Equal intervals from a start. The interval is some nanoseconds above 0, and finite: the most
/// an `f64` holds for a rate too low to send twice in any run. Only its constructors make one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Schedule {
    interval_ns: f64,
}

impl Schedule {
    /// One send every `interval`; `None` for no time at all, which would have every send due at
    /// once.
    pub(super) const fn every(interval: Duration) -> Option<Self> {
        if interval.is_zero() {
            None
        } else {
            Some(Self::of_nanos(interval.as_secs_f64() * NANOS_PER_SECOND))
        }
    }

    /// Sends of `bytes` each at `rate`. Both are above 0, and the rate finite, so the interval is
    /// too, once a rate too high or too low for an `f64` of nanoseconds is held to its least or
    /// most.
    pub(super) fn at_rate(rate: Rate, bytes: NonZeroU16) -> Self {
        let bits = f64::from(bytes.get()) * BITS_PER_BYTE;
        Self::of_nanos(bits / (rate.get() * BITS_PER_MEGABIT) * NANOS_PER_SECOND)
    }

    /// An interval of `nanos`, held between the least and the most nanoseconds above 0 an `f64`
    /// holds: `max` and `min` take the bound over a `NaN`, which no constructor gives, so it would
    /// be the least.
    const fn of_nanos(nanos: f64) -> Self {
        Self {
            interval_ns: nanos.max(f64::MIN_POSITIVE).min(f64::MAX),
        }
    }

    /// When send `n` is due, from the start; `None` if that is beyond any time a run reaches.
    pub(super) fn due(self, n: u32) -> Option<Duration> {
        Duration::try_from_secs_f64(f64::from(n) * self.interval_ns / NANOS_PER_SECOND).ok()
    }

    /// Each send from `first` that is due before `end`, in order, with its number: send `n` at
    /// `first` plus [`Self::due`]`(n)`. None is due from a first that never comes, and every one
    /// is before an end that never comes.
    pub(super) fn due_from(
        self,
        first: Deadline,
        end: Deadline,
    ) -> impl Iterator<Item = (u32, Instant)> {
        (0..=u32::MAX).map_while(move |n| {
            let Deadline::At(first) = first else {
                return None;
            };
            let due = first.checked_add(self.due(n)?)?;
            (Deadline::At(due) < end).then_some((n, due))
        })
    }

    /// The time between two sends, to the nanosecond: how late a send may be before it counts as
    /// late.
    pub(super) fn interval(self) -> Duration {
        Duration::try_from_secs_f64(self.interval_ns / NANOS_PER_SECOND).unwrap_or(Duration::MAX)
    }
}

/// One send every `every`, which is above 0.
impl From<PositiveSeconds> for Schedule {
    fn from(every: PositiveSeconds) -> Self {
        Self::of_nanos(every.get().as_secs_f64() * NANOS_PER_SECOND)
    }
}

#[cfg(test)]
mod tests;
