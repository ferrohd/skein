// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the range check of the numbers that leave out 0.

use proptest::prelude::*;
use rstest::rstest;

use super::*;

#[rstest]
#[case::the_start(1, 1..=16, Some(1))]
#[case::the_end(16, 1..=16, Some(16))]
#[case::below(0, 1..=16, None)]
#[case::above(17, 1..=16, None)]
#[case::zero_in_a_range_that_holds_it(0, 0..=16, None)]
fn a_byte_is_kept_when_the_range_holds_it_and_it_is_not_zero(
    #[case] n: u8,
    #[case] range: RangeInclusive<u8>,
    #[case] kept: Option<u8>,
) {
    assert_eq!(nonzero_in(n, &range).map(NonZeroU8::get), kept);
}

proptest! {
    /// Against std's `contains`, over every range, empty ones included.
    #[test]
    fn a_byte_is_kept_exactly_when_the_range_contains_it_and_it_is_not_zero(
        n: u8,
        start: u8,
        end: u8,
    ) {
        let range = start..=end;
        prop_assert_eq!(
            nonzero_in(n, &range).map(NonZeroU8::get),
            (range.contains(&n) && n != 0).then_some(n)
        );
    }
}
