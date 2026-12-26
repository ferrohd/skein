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
    use std::ops::RangeTo;

    use rstest::rstest;
    use skein_common::testing::ms;

    use super::*;

    fn rate(mbps: f64) -> Rate {
        Rate::try_from(mbps).expect("a rate")
    }

    #[rstest]
    #[case::the_probe_50_a_second(
        Schedule::every(ms(20)),
        [
            (0, ms(0)),
            (1, ms(20)),
            (50, ms(1000)),
            (180_000, ms(3_600_000)),
        ]
    )]
    // 1000 B = 8000 bit at 2 Mb/s: 4 ms each.
    #[case::datagrams_of_1000_b_at_2_mbps(
        Schedule::at_rate(rate(2.0), 1000),
        [(0, ms(0)), (1, ms(4)), (250, ms(1000)), (2500, ms(10_000))]
    )]
    // 1472 B = 11 776 bit at 1 Mb/s: 11.776 ms each.
    #[case::datagrams_of_1472_b_at_1_mbps(
        Schedule::at_rate(rate(1.0), 1472),
        [
            (0, ms(0)),
            (1, Duration::from_micros(11_776)),
            (1000, Duration::from_millis(11_776)),
            (85, Duration::from_micros(1_000_960)),
        ]
    )]
    fn sends_are_due_at_whole_intervals_from_the_start(
        #[case] schedule: Schedule,
        #[case] expected: [(u32, Duration); 4],
    ) {
        for (n, due) in expected {
            let at = schedule.due(n).expect("within a run");
            let error = at.abs_diff(due);
            assert!(
                error < Duration::from_micros(1),
                "send {n} at {at:?}, not {due:?}"
            );
        }
    }

    #[test]
    fn a_rate_too_low_to_send_twice_in_any_run_never_sends_again() {
        let schedule = Schedule::at_rate(rate(1e-300), 1472);
        assert_eq!(schedule.due(0), Some(Duration::ZERO));
        assert_eq!(schedule.due(1), None);
        assert_eq!(schedule.interval(), Duration::MAX);
    }

    /// About 1.4e19 s between sends: a `Duration` (u64 seconds), but past any instant (Linux's
    /// `timespec` counts i64 seconds).
    fn past_any_instant() -> Schedule {
        Schedule::every(Duration::from_secs(u64::MAX / 4 * 3))
    }

    /// A rate whose second send is past any `Duration`.
    fn past_any_duration() -> Schedule {
        Schedule::at_rate(rate(1e-300), 1472)
    }

    #[test]
    fn a_send_past_any_instant_is_a_duration_and_one_past_any_duration_none() {
        assert!(past_any_instant().due(1).is_some());
        assert_eq!(past_any_duration().due(1), None);
    }

    #[rstest]
    // The first send and the end from the test's start, and the sends of every 20 ms from 0 that
    // are due.
    #[case::until_50_ms(Schedule::every(ms(20)), Some(Duration::ZERO), Some(ms(50)), ..3)]
    #[case::the_end_is_not_due(Schedule::every(ms(20)), Some(Duration::ZERO), Some(ms(40)), ..2)]
    #[case::no_first(Schedule::every(ms(20)), None, Some(ms(50)), ..0)]
    #[case::no_end(Schedule::every(ms(20)), Some(Duration::ZERO), None, ..4)]
    #[case::send_1_is_past_any_instant(past_any_instant(), Some(Duration::ZERO), None, ..1)]
    #[case::send_1_is_past_any_duration(past_any_duration(), Some(Duration::ZERO), None, ..1)]
    fn sends_are_due_from_their_first_until_before_the_end(
        #[case] schedule: Schedule,
        #[case] first: Option<Duration>,
        #[case] end: Option<Duration>,
        #[case] expected: RangeTo<usize>,
    ) {
        let start = Instant::now();
        let from_start = |time| start.checked_add(time).expect("an instant");
        let sends = [0, 1, 2, 3].map(|n| (n, from_start(ms(20).saturating_mul(n))));
        let due: Vec<_> = schedule
            .due_from(first.map(from_start), end.map(from_start))
            .take(sends.len())
            .collect();
        assert_eq!(due, sends[expected]);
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
