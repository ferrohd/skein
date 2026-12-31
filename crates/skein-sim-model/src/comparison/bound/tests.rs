// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a comparison's threshold: its text form, and which statistics pass it.

use rstest::rstest;
use skein_common::testing::assert_text_forms;

use super::*;

#[test]
fn statistics_have_text_forms_that_read_back() {
    assert_text_forms::<Statistic>(&["ratio", "difference"]);
}

#[rstest]
#[case::a_ratio_at_least("ratio >= 1.5", Statistic::Ratio, Inequality::AtLeast, 1.5)]
#[case::a_difference_below_zero("difference < 0", Statistic::Difference, Inequality::Below, 0.0)]
#[case::without_spaces("ratio<=2", Statistic::Ratio, Inequality::AtMost, 2.0)]
#[case::a_negative_difference("difference > -0.5", Statistic::Difference, Inequality::Above, -0.5)]
fn a_threshold_reads_its_statistic_comparison_and_bound(
    #[case] text: &str,
    #[case] statistic: Statistic,
    #[case] inequality: Inequality,
    #[case] bound: f64,
) {
    let parsed: Bound = text.parse().expect("a threshold");
    assert_eq!(
        (parsed.statistic(), parsed.inequality(), parsed.bound()),
        (statistic, inequality, bound)
    );
    assert_eq!(parsed.to_string().parse::<Bound>(), Ok(parsed));
}

#[rstest]
#[case::no_comparison("ratio 1.5", "invalid")]
#[case::an_unknown_statistic("mean >= 1", "statistic")]
#[case::an_unknown_comparison("ratio => 1", "comparison")]
#[case::not_a_number("ratio >= x", "bound")]
#[case::infinite("ratio >= inf", "invalid")]
#[case::equal("difference == 0", "equal")]
#[case::a_ratio_bound_of_zero("ratio > 0", "ratio-at-most-zero")]
#[case::a_negative_ratio_bound("ratio < -1", "ratio-at-most-zero")]
fn a_threshold_that_is_none_is_refused(#[case] text: &str, #[case] expected: &str) {
    let kind = match text.parse::<Bound>() {
        Err(BoundError::Invalid(_)) => "invalid",
        Err(BoundError::Statistic(_)) => "statistic",
        Err(BoundError::Comparison(_)) => "comparison",
        Err(BoundError::Bound(_)) => "bound",
        Err(BoundError::Equal(_)) => "equal",
        Err(BoundError::RatioAtMostZero(_)) => "ratio-at-most-zero",
        Ok(bound) => panic!("{text} read as {bound}"),
    };
    assert_eq!(kind, expected);
}

#[rstest]
#[case::below("difference < 0", -0.1, true)]
#[case::not_below_at_the_bound("difference < 0", 0.0, false)]
#[case::at_most_at_the_bound("difference <= 0", 0.0, true)]
#[case::above("ratio > 1", 1.01, true)]
#[case::at_least_at_the_bound("ratio >= 1.5", 1.5, true)]
#[case::at_least_below_it("ratio >= 1.5", 1.49, false)]
#[case::infinity_is_at_least_any_bound("ratio >= 1.5", f64::INFINITY, true)]
#[case::nan_keeps_none("ratio >= 1.5", f64::NAN, false)]
fn a_threshold_holds_for_a_value_its_comparison_keeps(
    #[case] text: &str,
    #[case] value: f64,
    #[case] expected: bool,
) {
    let bound: Bound = text.parse().expect("a threshold");
    assert_eq!(bound.holds(value), expected);
}
