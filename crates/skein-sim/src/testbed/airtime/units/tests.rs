// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the airtime's units.

use rstest::rstest;

use super::*;

/// A word of `n` octets.
fn word(n: u64) -> NonZeroU64 {
    NonZeroU64::new(n).expect("a word")
}

#[test]
fn octets_add_up_and_have_eight_bits_each() {
    let frame = Octets::from(1500);
    let fcs = Octets::new(4);
    assert_eq!(frame.saturating_add(fcs), Octets::new(1504));
    assert_eq!(frame.bits(), 12_000);
    assert_eq!(
        Octets::new(u64::MAX).saturating_add(fcs),
        Octets::new(u64::MAX),
        "saturated"
    );
    assert_eq!(Octets::new(u64::MAX).bits(), u64::MAX, "saturated");
}

#[rstest]
#[case::none(0, 0)]
#[case::a_word(4, 4)]
#[case::an_octet_past_it(5, 8)]
#[case::an_octet_short_of_two(7, 8)]
fn octets_are_padded_to_whole_words(#[case] octets: u64, #[case] padded: u64) {
    assert_eq!(Octets::new(octets).padded_to(word(4)), Octets::new(padded));
}

#[rstest]
#[case::t_0(Duration::ZERO, 0)]
#[case::just_before_1_s(Duration::from_nanos(999_999_999), 0)]
#[case::at_1_s(Duration::from_secs(1), 1)]
#[case::at_2_5_s(Duration::from_millis(2500), 2)]
fn a_time_falls_in_the_second_it_is_past_the_start_of(#[case] at: Duration, #[case] start_s: u64) {
    let second = RunSecond::of(at);
    assert_eq!(second.start(), Duration::from_secs(start_s));
    assert_eq!(
        second.next().start(),
        Duration::from_secs(start_s.saturating_add(1))
    );
}

#[test]
fn the_seconds_up_to_one_leave_it_out() {
    let first = RunSecond::of(Duration::from_secs(2));
    let starts: Vec<Duration> = first
        .up_to(RunSecond::of(Duration::from_secs(5)))
        .map(RunSecond::start)
        .collect();
    assert_eq!(starts, [2, 3, 4].map(Duration::from_secs));
    assert_eq!(first.up_to(first).count(), 0);
    assert_eq!(first.up_to(RunSecond::FIRST).count(), 0, "none before it");
}
