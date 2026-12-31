// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the schedules and the deadlines.

use std::ops::RangeTo;

use rstest::rstest;
use skein_common::testing::ms;

use super::*;

fn rate(mbps: f64) -> Rate {
    Rate::try_from(mbps).expect("a rate")
}

/// `n` bytes, which is not 0.
fn bytes(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).expect("bytes")
}

/// One send every `interval`, which is not 0.
fn every(interval: Duration) -> Schedule {
    Schedule::every(interval).expect("an interval")
}

#[rstest]
#[case::the_probe_50_a_second(
    every(ms(20)),
    [
        (0, ms(0)),
        (1, ms(20)),
        (50, ms(1000)),
        (180_000, ms(3_600_000)),
    ]
)]
// 1000 B = 8000 bit at 2 Mb/s: 4 ms each.
#[case::datagrams_of_1000_b_at_2_mbps(
    Schedule::at_rate(rate(2.0), bytes(1000)),
    [(0, ms(0)), (1, ms(4)), (250, ms(1000)), (2500, ms(10_000))]
)]
// 1472 B = 11 776 bit at 1 Mb/s: 11.776 ms each.
#[case::datagrams_of_1472_b_at_1_mbps(
    Schedule::at_rate(rate(1.0), bytes(1472)),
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
    let schedule = Schedule::at_rate(rate(1e-300), bytes(1472));
    assert_eq!(schedule.due(0), Some(Duration::ZERO));
    assert_eq!(schedule.due(1), None);
    assert_eq!(schedule.interval(), Duration::MAX);
}

#[rstest]
// Its interval, 2.4e321 ns, is past an `f64`: held to the most one holds, so send 0 is still at 0.
#[case::the_least_rate_an_f64_holds(rate(f64::from_bits(1)), Some(Duration::ZERO), None)]
// Its interval, 0 ns as an `f64`, is held to the least above 0: every send is due at the start, none
// before it.
#[case::the_most_rate_an_f64_holds(rate(f64::MAX), Some(Duration::ZERO), Some(Duration::ZERO))]
fn a_rate_past_what_an_f64_holds_has_an_interval_above_0_and_finite(
    #[case] rate: Rate,
    #[case] first: Option<Duration>,
    #[case] second: Option<Duration>,
) {
    let schedule = Schedule::at_rate(rate, bytes(1));
    assert!(
        schedule.interval_ns > 0.0 && schedule.interval_ns.is_finite(),
        "{schedule:?}"
    );
    assert_eq!((schedule.due(0), schedule.due(1)), (first, second));
}

#[test]
fn no_time_between_sends_is_no_schedule() {
    assert_eq!(Schedule::every(Duration::ZERO), None);
    assert_eq!(
        Schedule::every(Duration::from_nanos(1)).map(Schedule::interval),
        Some(Duration::from_nanos(1))
    );
}

#[test]
fn a_schedule_of_positive_seconds_is_the_same_as_of_their_time() {
    let every = PositiveSeconds::try_from(30.0).expect("30 s");
    assert_eq!(Schedule::from(every), self::every(Duration::from_secs(30)));
}

/// About 1.4e19 s between sends: a `Duration` (u64 seconds), but past any instant (Linux's
/// `timespec` counts i64 seconds).
fn past_any_instant() -> Schedule {
    every(Duration::from_secs(u64::MAX / 4 * 3))
}

/// A rate whose second send is past any `Duration`.
fn past_any_duration() -> Schedule {
    Schedule::at_rate(rate(1e-300), bytes(1472))
}

#[test]
fn a_send_past_any_instant_is_a_duration_and_one_past_any_duration_none() {
    assert!(past_any_instant().due(1).is_some());
    assert_eq!(past_any_duration().due(1), None);
}

#[rstest]
// The first send and the end from the test's start (`None`: never), and the sends of every 20 ms
// from 0 that are due.
#[case::until_50_ms(every(ms(20)), Some(Duration::ZERO), Some(ms(50)), ..3)]
#[case::the_end_is_not_due(every(ms(20)), Some(Duration::ZERO), Some(ms(40)), ..2)]
#[case::no_first(every(ms(20)), None, Some(ms(50)), ..0)]
#[case::no_end(every(ms(20)), Some(Duration::ZERO), None, ..4)]
#[case::send_1_is_past_any_instant(past_any_instant(), Some(Duration::ZERO), None, ..1)]
#[case::send_1_is_past_any_duration(past_any_duration(), Some(Duration::ZERO), None, ..1)]
fn sends_are_due_from_their_first_until_before_the_end(
    #[case] schedule: Schedule,
    #[case] first: Option<Duration>,
    #[case] end: Option<Duration>,
    #[case] expected: RangeTo<usize>,
) {
    let start = Instant::now();
    let from_start =
        |time: Option<Duration>| time.map_or(Deadline::Never, |time| Deadline::after(start, time));
    let sends = [0, 1, 2, 3].map(|n| {
        let due = start
            .checked_add(ms(20).saturating_mul(n))
            .expect("an instant");
        (n, due)
    });
    let due: Vec<_> = schedule
        .due_from(from_start(first), from_start(end))
        .take(sends.len())
        .collect();
    assert_eq!(due, sends[expected]);
}

#[test]
fn the_interval_is_the_time_between_two_sends() {
    assert_eq!(
        every(Duration::from_millis(20)).interval(),
        Duration::from_millis(20)
    );
    assert_eq!(
        Schedule::at_rate(rate(2.0), bytes(1000)).interval(),
        Duration::from_millis(4)
    );
}

#[test]
fn never_comes_after_every_instant_and_after_past_any_instant_is_never() {
    let now = Instant::now();
    let later = Deadline::after(now, ms(1));
    assert!(Deadline::At(now) < later && later < Deadline::Never);
    assert_eq!(Deadline::after(now, Duration::MAX), Deadline::Never);
    assert!(later.has_come(now.checked_add(ms(1)).expect("an instant")));
    assert!(!later.has_come(now));
    assert!(!Deadline::Never.has_come(now));
}

#[tokio::test(start_paused = true)]
async fn a_future_is_waited_for_until_the_deadline_and_for_ever_without_one() {
    let start = Instant::now();
    let slow = tokio::time::sleep(ms(30));
    assert_eq!(Deadline::after(start, ms(20)).within(slow).await, None);
    let slow = tokio::time::sleep(ms(30));
    assert_eq!(Deadline::Never.within(slow).await, Some(()));
    assert_eq!(start.elapsed(), ms(50));
}

#[test]
fn a_nan_of_nanoseconds_is_the_least_interval() {
    assert_eq!(Schedule::of_nanos(f64::NAN).interval_ns, f64::MIN_POSITIVE);
}
