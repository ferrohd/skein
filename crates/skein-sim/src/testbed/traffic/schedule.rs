// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! When a flow's datagrams, or a capped stream's chunks, go out (ADR-110): the n-th, from 0, n
//! intervals after the flow or the connection starts. Each send takes its time from this schedule,
//! not from the send before it, so one late send delays no later one, and a rate holds on average
//! whatever the timer's granularity: those due while a send was late go out at once.

use std::time::Duration;

use skein_sim_model::units::Rate;
use tokio::time::Instant;

/// Nanoseconds in a second.
const NANOS_PER_SECOND: f64 = 1e9;
/// Bits in a megabit (a rate's unit, [`Rate`]).
const BITS_PER_MEGABIT: f64 = 1e6;

/// Equal intervals from a start.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Schedule {
    /// Nanoseconds between two sends: above 0 and finite.
    interval_ns: f64,
}

impl Schedule {
    /// One send every `interval`, which is above 0.
    pub(super) fn every(interval: Duration) -> Self {
        Self {
            interval_ns: interval.as_secs_f64() * NANOS_PER_SECOND,
        }
    }

    /// Sends of `bytes` each at `rate`.
    pub(super) fn at_rate(rate: Rate, bytes: u16) -> Self {
        let bits = f64::from(bytes) * 8.0;
        Self {
            interval_ns: bits / (rate.get() * BITS_PER_MEGABIT) * NANOS_PER_SECOND,
        }
    }

    /// When send `n` is due, from the start; `None` if that is beyond any time a run reaches.
    pub(super) fn due(self, n: u32) -> Option<Duration> {
        Duration::try_from_secs_f64(f64::from(n) * self.interval_ns / NANOS_PER_SECOND).ok()
    }

    /// Each send from `first` that is due before `end`, in order, with its number: send `n` at
    /// `first` plus [`Self::due`]`(n)`. `None` is beyond any instant: none is due from such a first,
    /// and every one is before such an end.
    pub(super) fn due_from(
        self,
        first: Option<Instant>,
        end: Option<Instant>,
    ) -> impl Iterator<Item = (u32, Instant)> {
        (0..=u32::MAX).map_while(move |n| {
            let due = first?.checked_add(self.due(n)?)?;
            end.is_none_or(|end| due < end).then_some((n, due))
        })
    }

    /// The time between two sends, to the nanosecond: how late a send may be before it counts as
    /// late.
    pub(super) fn interval(self) -> Duration {
        Duration::try_from_secs_f64(self.interval_ns / NANOS_PER_SECOND).unwrap_or(Duration::MAX)
    }
}

#[cfg(test)]
mod tests {
    use skein_common::testing::ms;

    use super::*;

    fn rate(mbps: f64) -> Rate {
        Rate::try_from(mbps).expect("a rate")
    }

    #[test]
    fn sends_are_due_at_whole_intervals_from_the_start() {
        for (case, schedule, expected) in [
            (
                "the probe: 50 a second",
                Schedule::every(ms(20)),
                [
                    (0, ms(0)),
                    (1, ms(20)),
                    (50, ms(1000)),
                    (180_000, ms(3_600_000)),
                ],
            ),
            // 1000 B = 8000 bit at 2 Mb/s: 4 ms each.
            (
                "1000-B datagrams at 2 Mb/s",
                Schedule::at_rate(rate(2.0), 1000),
                [(0, ms(0)), (1, ms(4)), (250, ms(1000)), (2500, ms(10_000))],
            ),
            // 1472 B = 11 776 bit at 1 Mb/s: 11.776 ms each.
            (
                "1472-B datagrams at 1 Mb/s",
                Schedule::at_rate(rate(1.0), 1472),
                [
                    (0, ms(0)),
                    (1, Duration::from_micros(11_776)),
                    (1000, Duration::from_millis(11_776)),
                    (85, Duration::from_micros(1_000_960)),
                ],
            ),
        ] {
            for (n, due) in expected {
                let at = schedule.due(n).expect("within a run");
                let error = at.abs_diff(due);
                assert!(
                    error < Duration::from_micros(1),
                    "{case}: send {n} at {at:?}, not {due:?}"
                );
            }
        }
    }

    #[test]
    fn a_rate_too_low_to_send_twice_in_any_run_never_sends_again() {
        let schedule = Schedule::at_rate(rate(1e-300), 1472);
        assert_eq!(schedule.due(0), Some(Duration::ZERO));
        assert_eq!(schedule.due(1), None);
        assert_eq!(schedule.interval(), Duration::MAX);
    }

    #[test]
    fn sends_are_due_from_their_first_until_before_the_end() {
        let first = Instant::now();
        let every_20_ms = Schedule::every(ms(20));
        let sends = [0, 1, 2, 3].map(|n| (n, first + ms(20 * u64::from(n))));
        // About 1.4e19 s: a `Duration` (u64 seconds), but past any instant (Linux's `timespec`
        // counts i64 seconds).
        let past_any_instant = Schedule::every(Duration::from_secs(u64::MAX / 4 * 3));
        assert!(past_any_instant.due(1).is_some());
        let past_any_duration = Schedule::at_rate(rate(1e-300), 1472);
        assert_eq!(past_any_duration.due(1), None);
        for (case, schedule, first, end, expected) in [
            (
                "until 50 ms",
                every_20_ms,
                Some(first),
                Some(first + ms(50)),
                &sends[..3],
            ),
            (
                "the end is not due",
                every_20_ms,
                Some(first),
                Some(first + ms(40)),
                &sends[..2],
            ),
            ("no first", every_20_ms, None, Some(first + ms(50)), &[]),
            ("no end", every_20_ms, Some(first), None, &sends[..]),
            (
                "send 1 is past any instant",
                past_any_instant,
                Some(first),
                None,
                &sends[..1],
            ),
            (
                "send 1 is past any Duration",
                past_any_duration,
                Some(first),
                None,
                &sends[..1],
            ),
        ] {
            let due: Vec<_> = schedule.due_from(first, end).take(sends.len()).collect();
            assert_eq!(due, expected, "{case}");
        }
    }

    #[test]
    fn the_interval_is_the_time_between_two_sends() {
        assert_eq!(
            Schedule::every(Duration::from_millis(20)).interval(),
            Duration::from_millis(20)
        );
        assert_eq!(
            Schedule::at_rate(rate(2.0), 1000).interval(),
            Duration::from_millis(4)
        );
    }
}
