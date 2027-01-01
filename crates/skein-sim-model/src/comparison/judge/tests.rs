// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a comparison's judgement: the expected numbers are worked out apart from the code, with
//! `SciPy` 1.15's `stats.t.ppf` and Python's `statistics` (2026-12-30).

use std::collections::BTreeSet;
use std::fmt::Write as _;

use proptest::prelude::*;
use rstest::rstest;

use super::*;
use crate::comparison::Comparisons;
use crate::testing::static_node;

/// Close enough for numbers worked out to six decimals or more.
const TOLERANCE: f64 = 1e-6;

#[track_caller]
fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < TOLERANCE,
        "{actual} is not {expected}"
    );
}

#[track_caller]
fn variant(name: &str) -> VariantName {
    VariantName::try_from(name.to_owned()).expect("a variant's name")
}

#[track_caller]
fn bound(text: &str) -> Bound {
    text.parse().expect("a threshold")
}

/// A comparison of variant `fast` with `baselines`, by `thresholds`: the files of a scenario per
/// variant, each of nodes 1 and 4 and a probe between them.
fn compare(baselines: &[&str], thresholds: &[&str]) -> Compare {
    let scenario = |name: &str| {
        format!(
            "name = \"{name}\"\nduration_s = 60\nseed = 1\n{}eud = {{ attached = true }}\n\
             {}eud = {{ attached = true }}\n\
             [[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = 1\nto = 4\n",
            static_node(1, 0.0),
            static_node(4, 100.0)
        )
    };
    let names: Vec<&str> = std::iter::once("fast")
        .chain(baselines.iter().copied())
        .collect();
    let files: Vec<(String, String)> = names
        .iter()
        .map(|name| (format!("{name}.toml"), scenario(name)))
        .collect();
    let mut text = String::from("name = \"c\"\n[variants]\n");
    for name in &names {
        writeln!(text, "{name} = {{ scenario = \"{name}.toml\" }}").expect("a line");
    }
    let quoted = |list: &[&str]| {
        list.iter()
            .map(|item| format!("{item:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    write!(
        text,
        "[[compare]]\nmetric = \"delay_s\"\nflow = \"p\"\naggregation = \"med\"\n\
         variant = \"fast\"\nbaselines = [{}]\nthresholds = [{}]\n",
        quoted(baselines),
        quoted(thresholds)
    )
    .expect("the table");
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect();
    Comparisons::from_text(&text, &files)
        .unwrap_or_else(|e| panic!("{e}"))
        .compares()
        .first()
        .clone()
}

/// Runs of `name` with seeds 1, 2, … and these values.
fn runs(name: &str, values: &[Option<f64>]) -> (VariantName, BTreeMap<Seed, Option<f64>>) {
    (
        variant(name),
        (1..).map(Seed::from).zip(values.iter().copied()).collect(),
    )
}

/// The judgement of `compare` against its first baseline.
fn first(judgement: &CompareJudgement<'_>) -> Against {
    judgement.against.first().clone()
}

#[rstest]
#[case::two_degrees(2.0, 2.919_985_580_353_724)]
#[case::four_degrees(4.0, 2.131_846_786_326_649)]
#[case::nine_degrees(9.0, 1.833_112_932_656_237)]
#[case::twenty_nine_degrees(29.0, 1.699_127_026_533_497)]
fn students_t_quantile_at_95_percent_is_the_tables(#[case] freedom: f64, #[case] expected: f64) {
    close(t_quantile(freedom), expected);
}

/// T2's form: a variant twice as fast, more or less, as its baseline in three pairs.
#[test]
fn the_ratio_is_the_geometric_mean_with_students_t_interval_of_the_log_ratios() {
    let pairs: Vec<Pair> = [(2.0, 1.0), (2.2, 1.0), (1.8, 1.0)]
        .into_iter()
        .zip(1..)
        .map(|((a, b), seed)| Pair {
            seed: Seed::from(seed),
            variant: Some(a),
            baseline: Some(b),
        })
        .collect();
    let Ok(Estimate::StudentT {
        pairs: 3,
        point,
        interval,
        ..
    }) = estimate(Statistic::Ratio, &pairs)
    else {
        panic!("Student's t of 3 pairs");
    };
    close(point, 1.993_310_986_825_192_8);
    close(interval.low, 1.682_996_059_921_442);
    close(interval.high, 2.360_842_538_385_673_3);
    let difference = estimate(Statistic::Difference, &pairs).expect("an estimate");
    close(difference.point().expect("a point"), 1.0);
    let interval = difference.interval().expect("an interval");
    close(interval.low, 0.662_829_107_830_590_2);
    close(interval.high, 1.337_170_892_169_409_9);
}

/// T12's form: fast repair's reroutes against stock's, lower being better.
#[test]
fn a_variant_that_beats_its_baseline_holds_a_ratio_below_1_and_a_difference_below_0() {
    let compare = compare(&["stock"], &["ratio < 1", "difference < 0"]);
    let values = RunValues::from([
        runs("fast", &[Some(0.8), Some(1.1), Some(0.9)]),
        runs("stock", &[Some(2.5), Some(3.0), Some(2.2)]),
    ]);
    let judgement = compare.judge(&values);
    let against = first(&judgement);
    let ratio = against.ratio.clone().expect("a ratio");
    close(ratio.point().expect("a point"), 0.363_424_118_566_427_9);
    let interval = ratio.interval().expect("an interval");
    close(interval.low, 0.295_340_223_520_821_95);
    close(interval.high, 0.447_203_189_532_608_3);
    let difference = against.difference.clone().expect("a difference");
    close(
        difference.point().expect("a point"),
        -1.633_333_333_333_333_3,
    );
    assert_eq!(
        against.verdicts,
        [
            (bound("ratio < 1"), CompareVerdict::Pass),
            (bound("difference < 0"), CompareVerdict::Pass)
        ]
    );
    assert!(judgement.held());
}

/// An interval from 1.683 to 2.361: where the threshold's bound lies against it decides.
#[rstest]
#[case::below_the_whole_interval("ratio >= 1.5", CompareVerdict::Pass)]
#[case::at_its_lower_end("ratio >= 1.682996", CompareVerdict::Pass)]
#[case::within_it("ratio >= 2", CompareVerdict::Inconclusive)]
#[case::above_it("ratio >= 2.5", CompareVerdict::Fail)]
#[case::above_it_for_at_most("ratio <= 2.5", CompareVerdict::Pass)]
#[case::within_it_for_below("ratio < 2", CompareVerdict::Inconclusive)]
#[case::below_it_for_below("ratio < 1.5", CompareVerdict::Fail)]
#[case::of_the_difference_below_it("difference > 0.5", CompareVerdict::Pass)]
#[case::of_the_difference_within_it("difference > 1", CompareVerdict::Inconclusive)]
fn a_threshold_holds_if_the_whole_interval_keeps_it_fails_if_none_does(
    #[case] threshold: &str,
    #[case] expected: CompareVerdict,
) {
    let compare = compare(&["slow"], &[threshold]);
    let values = RunValues::from([
        runs("fast", &[Some(2.0), Some(2.2), Some(1.8)]),
        runs("slow", &[Some(1.0), Some(1.0), Some(1.0)]),
    ]);
    let judgement = compare.judge(&values);
    assert_eq!(first(&judgement).verdicts, [(bound(threshold), expected)]);
    assert_eq!(judgement.held(), expected == CompareVerdict::Pass);
}

/// Values a mean cannot take: a reroute that never recovered (∞), a flow that carried nothing (0).
#[rstest]
#[case::the_variant_never_recovered_in_one_run(
    &[Some(f64::INFINITY), Some(2.0), Some(2.0)],
    &[Some(1.0), Some(1.0), Some(1.0)],
    "ratio >= 1.5",
    (Some(2.0), Some((2.0, f64::INFINITY)), 0),
    CompareVerdict::Pass
)]
#[case::the_baseline_carried_nothing_in_one_run(
    &[Some(1.0), Some(1.0), Some(1.0)],
    &[Some(0.0), Some(1.0), Some(1.0)],
    "ratio > 1",
    (Some(1.0), Some((1.0, f64::INFINITY)), 0),
    CompareVerdict::Inconclusive
)]
#[case::the_baseline_never_recovered_in_one_run(
    &[Some(1.0), Some(1.0), Some(0.5)],
    &[Some(f64::INFINITY), Some(2.0), Some(2.0)],
    "ratio < 1",
    (Some(0.25), Some((0.0, 0.5)), 0),
    CompareVerdict::Pass
)]
#[case::both_never_recovered_in_one_run(
    &[Some(f64::INFINITY), Some(1.0), Some(1.0)],
    &[Some(f64::INFINITY), Some(2.0), Some(2.0)],
    "ratio < 1",
    (Some(0.5), Some((0.5, 0.5)), 1),
    CompareVerdict::Inconclusive
)]
#[case::every_pair_undefined(
    &[Some(0.0), Some(0.0), Some(0.0)],
    &[Some(0.0), Some(0.0), Some(0.0)],
    "ratio < 1",
    (None, None, 3),
    CompareVerdict::Inconclusive
)]
fn pairs_without_a_finite_log_ratio_are_bounded_by_their_own_ratios(
    #[case] fast: &[Option<f64>],
    #[case] slow: &[Option<f64>],
    #[case] threshold: &str,
    #[case] expected: (Option<f64>, Option<(f64, f64)>, usize),
    #[case] verdict: CompareVerdict,
) {
    let compare = compare(&["slow"], &[threshold]);
    let values = RunValues::from([runs("fast", fast), runs("slow", slow)]);
    let against = first(&compare.judge(&values));
    let ratio = against.ratio.clone().expect("an estimate");
    let undecided = match ratio {
        Estimate::EveryPair { undecided, .. } => undecided,
        Estimate::Undefined { pairs, .. } => pairs,
        Estimate::StudentT { .. } => panic!("{ratio} is a mean"),
    };
    let (point, interval, expected_undecided) = expected;
    match (ratio.point(), point) {
        (Some(actual), Some(expected)) => close(actual, expected),
        (actual, expected) => assert_eq!(actual, expected, "{ratio}"),
    }
    assert_eq!(
        ratio.interval().map(|i| (i.low, i.high)),
        interval,
        "{ratio}"
    );
    assert_eq!(
        (ratio.method(), undecided),
        (Method::EveryPair, expected_undecided)
    );
    assert_eq!(against.verdicts, [(bound(threshold), verdict)]);
}

#[test]
fn a_difference_stays_a_mean_where_only_the_ratio_has_no_logarithm() {
    let compare = compare(&["slow"], &[]);
    let values = RunValues::from([
        runs("fast", &[Some(1.0), Some(1.0), Some(1.0)]),
        runs("slow", &[Some(0.0), Some(1.0), Some(1.0)]),
    ]);
    let against = first(&compare.judge(&values));
    assert!(matches!(
        against.ratio,
        Ok(Estimate::EveryPair { undecided: 0, .. })
    ));
    let difference = against.difference.expect("a difference");
    assert_eq!(difference.method(), Method::StudentT);
}

#[test]
fn runs_pair_by_seed_and_those_without_a_partner_are_listed_apart() {
    let compare = compare(&["slow"], &["ratio > 1"]);
    let seeds = |name: &str, seeds: [u64; 4]| {
        (
            variant(name),
            seeds
                .into_iter()
                .map(|seed| (Seed::from(seed), Some(2.0)))
                .collect::<BTreeMap<_, _>>(),
        )
    };
    let values = RunValues::from([seeds("fast", [1, 2, 3, 4]), seeds("slow", [2, 3, 4, 5])]);
    let against = first(&compare.judge(&values));
    let paired: Vec<u64> = against.pairs.iter().map(|p| p.seed.get()).collect();
    assert_eq!(paired, [2, 3, 4]);
    assert_eq!(
        against.unpaired,
        [
            (variant("fast"), Seed::from(1)),
            (variant("slow"), Seed::from(5))
        ]
    );
}

#[rstest]
#[case::two_pairs(&[Some(2.0), Some(2.0)], &[Some(1.0), Some(1.0)], NoData::TooFewPairs { pairs: 2 })]
#[case::no_baseline_runs(&[Some(2.0), Some(2.0), Some(2.0)], &[], NoData::TooFewPairs { pairs: 0 })]
#[case::a_variant_run_without_samples(
    &[Some(2.0), None, Some(2.0)],
    &[Some(1.0), Some(1.0), Some(1.0)],
    NoData::NoSamples { variant: variant("fast"), seed: Seed::from(2) }
)]
#[case::an_unpaired_baseline_run_without_samples(
    &[Some(2.0), Some(2.0), Some(2.0)],
    &[Some(1.0), Some(1.0), Some(1.0), None],
    NoData::NoSamples { variant: variant("slow"), seed: Seed::from(4) }
)]
fn too_few_pairs_or_a_run_that_measured_nothing_give_no_data(
    #[case] fast: &[Option<f64>],
    #[case] slow: &[Option<f64>],
    #[case] expected: NoData,
) {
    let compare = compare(&["slow"], &["ratio > 1"]);
    let values = RunValues::from([runs("fast", fast), runs("slow", slow)]);
    let judgement = compare.judge(&values);
    let against = first(&judgement);
    assert_eq!(against.ratio, Err(expected.clone()));
    assert_eq!(against.difference, Err(expected));
    assert_eq!(
        against.verdicts,
        [(bound("ratio > 1"), CompareVerdict::NoData)]
    );
    assert!(!judgement.held());
}

/// Pairs of the variant's value 2 and these baseline values: the estimate counts only the pairs
/// with both values, however many pairs there are.
#[rstest]
#[case::none_of_three(&[None, None, None], 0)]
#[case::one_of_three(&[Some(1.0), None, None], 1)]
#[case::two_of_four(&[None, Some(1.0), Some(1.0), None], 2)]
fn fewer_pairs_with_both_values_than_the_minimum_give_no_data(
    #[case] baselines: &[Option<f64>],
    #[case] valued: usize,
    #[values(Statistic::Ratio, Statistic::Difference)] statistic: Statistic,
) {
    let pairs: Vec<Pair> = baselines
        .iter()
        .zip(1..)
        .map(|(&baseline, seed)| Pair {
            seed: Seed::from(seed),
            variant: Some(2.0),
            baseline,
        })
        .collect();
    assert_eq!(
        estimate(statistic, &pairs),
        Err(NoData::TooFewPairs { pairs: valued })
    );
}

/// T2: the dual band must clear 1.5 times each single band, so the better one.
#[test]
fn a_comparison_holds_only_if_it_holds_against_every_baseline() {
    let compare = compare(&["mesh24", "mesh5"], &["ratio >= 1.5"]);
    let values = RunValues::from([
        runs("fast", &[Some(40.0), Some(42.0), Some(38.0)]),
        runs("mesh24", &[Some(20.0), Some(21.0), Some(19.0)]),
        runs("mesh5", &[Some(30.0), Some(31.0), Some(29.0)]),
    ]);
    let judgement = compare.judge(&values);
    let verdicts: Vec<CompareVerdict> = judgement
        .against
        .iter()
        .flat_map(|against| against.verdicts.iter().map(|&(_, verdict)| verdict))
        .collect();
    assert_eq!(verdicts, [CompareVerdict::Pass, CompareVerdict::Fail]);
    assert!(!judgement.held());
}

#[test]
fn a_comparison_without_thresholds_reports_its_statistics_and_holds() {
    let compare = compare(&["slow"], &[]);
    let values = RunValues::from([
        runs("fast", &[Some(2.0), Some(2.2), Some(1.8)]),
        runs("slow", &[Some(1.0), Some(1.0), Some(1.0)]),
    ]);
    let judgement = compare.judge(&values);
    let against = first(&judgement);
    assert_eq!(against.verdicts, []);
    assert!(against.ratio.is_ok() && against.difference.is_ok());
    assert!(judgement.held());
}

#[rstest]
#[case::a_pass(
    "ratio >= 1.5",
    "ratio = 1.993, 90 % interval 1.683 to 2.361 (Student's t, 3 pairs): >= 1.5"
)]
#[case::a_fail(
    "ratio >= 2.5",
    "ratio = 1.993, 90 % interval 1.683 to 2.361 (Student's t, 3 pairs): not >= 2.5"
)]
#[case::an_inconclusive_one(
    "difference > 1",
    "difference = 1, 90 % interval 0.6628 to 1.337 (Student's t, 3 pairs): not all of it > 1"
)]
fn a_reason_says_the_estimate_its_interval_and_the_bound(
    #[case] threshold: &str,
    #[case] expected: &str,
) {
    let compare = compare(&["slow"], &[threshold]);
    let values = RunValues::from([
        runs("fast", &[Some(2.0), Some(2.2), Some(1.8)]),
        runs("slow", &[Some(1.0), Some(1.0), Some(1.0)]),
    ]);
    let against = first(&compare.judge(&values));
    let (bound, verdict) = *against.verdicts.first().expect("a verdict");
    let reason = verdict.reason(bound, against.estimate(bound.statistic()));
    assert_eq!(reason.to_string(), expected);
}

#[test]
fn a_reason_without_data_says_why() {
    let estimate = Err(NoData::TooFewPairs { pairs: 2 });
    let reason = CompareVerdict::NoData.reason(bound("ratio > 1"), &estimate);
    assert_eq!(reason.to_string(), "2 pairs of runs, at least 3 needed");
}

#[test]
fn an_estimate_of_every_pair_says_how_many_were_undefined() {
    let compare = compare(&["slow"], &[]);
    let values = RunValues::from([
        runs("fast", &[Some(f64::INFINITY), Some(1.0), Some(1.0)]),
        runs("slow", &[Some(f64::INFINITY), Some(2.0), Some(2.0)]),
    ]);
    let against = first(&compare.judge(&values));
    let ratio = against.ratio.expect("an estimate");
    assert_eq!(
        ratio.to_string(),
        "ratio = 0.5, pairs from 0.5 to 0.5 (each pair's own, some not finite, 3 pairs, 1 undefined)"
    );
}

#[test]
fn an_estimate_no_pair_defines_has_no_point_and_says_so() {
    let compare = compare(&["slow"], &[]);
    let values = RunValues::from([
        runs("fast", &[Some(0.0), Some(0.0), Some(0.0)]),
        runs("slow", &[Some(0.0), Some(0.0), Some(0.0)]),
    ]);
    let ratio = first(&compare.judge(&values)).ratio.expect("an estimate");
    assert_eq!((ratio.point(), ratio.interval()), (None, None));
    assert_eq!(
        ratio.to_string(),
        "ratio = NaN, no interval (each pair's own, some not finite, 3 pairs, 3 undefined)"
    );
}

#[rstest]
#[case::four_digits(1.833_12, "1.833")]
#[case::a_whole_number(2.0, "2")]
#[case::more_digits_than_four(1_234.6, "1235")]
#[case::a_small_number(0.001_234_6, "0.001235")]
#[case::a_small_number_of_fewer_digits(0.025, "0.025")]
#[case::a_negative_number(-2.5, "-2.5")]
#[case::rounding_up_to_a_power_of_ten(99_999.4, "100000")]
#[case::a_tie_rounds_down_to_even(12_345.0, "12340")]
#[case::a_tie_rounds_up_to_even(12_355.0, "12360")]
#[case::above_1e21(3.333e21, "3333000000000000000000")]
#[case::avogadros_number(6.022_140_76e23, "602200000000000000000000")]
#[case::above_1e25(1.234e25, "12340000000000000000000000")]
#[case::rounding_up_to_a_power_of_ten_above_1e21(9.9995e22, "100000000000000000000000")]
#[case::zero(0.0, "0")]
#[case::minus_zero(-0.0, "-0")]
#[case::infinity(f64::INFINITY, "inf")]
#[case::minus_infinity(f64::NEG_INFINITY, "-inf")]
#[case::not_a_number(f64::NAN, "NaN")]
fn a_rounded_number_has_four_significant_digits(#[case] value: f64, #[case] expected: &str) {
    assert_eq!(Rounded(value).to_string(), expected);
}

/// `n` zeros, for the expectations too long to write out.
fn zeros(n: usize) -> String {
    "0".repeat(n)
}

#[rstest]
#[case::the_largest(f64::MAX, format!("1798{}", zeros(305)))]
#[case::the_most_negative(-f64::MAX, format!("-1798{}", zeros(305)))]
#[case::the_smallest_normal(f64::MIN_POSITIVE, format!("0.{}2225", zeros(307)))]
#[case::the_smallest_subnormal(f64::from_bits(1), format!("0.{}4941", zeros(323)))]
fn a_rounded_number_at_the_ends_of_f64_is_written_out_with_its_four_digits(
    #[case] value: f64,
    #[case] expected: String,
) {
    assert_eq!(Rounded(value).to_string(), expected);
}

proptest! {
    #[test]
    fn students_t_interval_holds_its_point_and_scales_with_the_variant(
        pairs in prop::collection::vec((0.1_f64..1_000.0, 0.1_f64..1_000.0), MIN_PAIRS..12),
        scale in 0.1_f64..10.0,
    ) {
        let make = |k: f64| -> Vec<Pair> {
            pairs
                .iter()
                .zip(1..)
                .map(|(&(a, b), seed)| Pair { seed: Seed::from(seed), variant: Some(a * k), baseline: Some(b) })
                .collect()
        };
        let ratio = estimate(Statistic::Ratio, &make(1.0)).expect("an estimate");
        let scaled = estimate(Statistic::Ratio, &make(scale)).expect("an estimate");
        let interval = ratio.interval().expect("an interval");
        let point = ratio.point().expect("a point");
        prop_assert_eq!(ratio.method(), Method::StudentT);
        prop_assert!(interval.low <= point && point <= interval.high);
        let relative = |a: f64, b: f64| ((a - b) / b).abs() < 1e-9;
        let scaled_interval = scaled.interval().expect("an interval");
        prop_assert!(relative(scaled.point().expect("a point"), point * scale));
        prop_assert!(relative(scaled_interval.low, interval.low * scale));
        prop_assert!(relative(scaled_interval.high, interval.high * scale));
    }

    #[test]
    fn more_pairs_of_the_same_spread_narrow_the_interval(
        pairs in prop::collection::vec((0.1_f64..1_000.0, 0.1_f64..1_000.0), MIN_PAIRS..8),
    ) {
        let make = |times: usize| -> Vec<Pair> {
            pairs
                .iter()
                .cycle()
                .take(pairs.len().saturating_mul(times))
                .zip(1..)
                .map(|(&(a, b), seed)| Pair { seed: Seed::from(seed), variant: Some(a), baseline: Some(b) })
                .collect()
        };
        let once = estimate(Statistic::Difference, &make(1)).expect("an estimate");
        let twice = estimate(Statistic::Difference, &make(2)).expect("an estimate");
        let width = |e: &Estimate| e.interval().map_or(f64::NAN, |i| i.high - i.low);
        prop_assert!(width(&twice) <= width(&once));
    }
}

/// A variant's runs: each seed, from a few, so two variants share some, with a value or none.
fn runs_by_seed() -> impl Strategy<Value = BTreeMap<Seed, Option<f64>>> {
    let seed = (0_u64..24).prop_map(Seed::from);
    prop::collection::btree_map(seed, prop::option::of(-1e6_f64..1e6), 0..16)
}

/// A finite `f64` of either sign: normal, subnormal or zero; as often as one in five, one of the
/// largest, from 1.797e308, where some round past `f64::MAX`.
fn finite_f64() -> impl Strategy<Value = f64> {
    use prop::num::f64::{NEGATIVE, NORMAL, POSITIVE, SUBNORMAL, ZERO};
    let largest = (any::<bool>(), 1.797e308..=f64::MAX)
        .prop_map(|(negative, value)| if negative { -value } else { value });
    prop_oneof![4 => POSITIVE | NEGATIVE | NORMAL | SUBNORMAL | ZERO, 1 => largest]
}

/// The significant digits of a decimal text: without its sign, its point and its leading zeros,
/// and in a whole number without its trailing zeros, which only place the point.
fn significant_digits(text: &str) -> usize {
    let unsigned = text.strip_prefix('-').unwrap_or(text);
    let digits: String = unsigned.chars().filter(|&c| c != '.').collect();
    let digits = digits.trim_start_matches('0');
    if unsigned.contains('.') {
        digits.len()
    } else {
        digits.trim_end_matches('0').len()
    }
}

#[rstest]
#[case::four_digits("1.833", 4)]
#[case::a_negative_fraction_with_leading_zeros("-0.001234", 4)]
#[case::a_whole_number_with_zeros_that_place_the_point("1200", 2)]
#[case::a_zero_within_the_digits("10.5", 3)]
#[case::zero("0", 0)]
#[case::noise_digits("602200000000000027262976", 24)]
fn the_significant_digits_of_a_text_leave_out_its_sign_point_and_zeros_that_place_the_point(
    #[case] text: &str,
    #[case] digits: usize,
) {
    assert_eq!(significant_digits(text), digits);
}

proptest! {
    #[test]
    fn a_rounded_number_is_a_decimal_of_four_significant_digits_within_half_a_unit_of_the_last(
        value in finite_f64(),
    ) {
        let text = Rounded(value).to_string();
        let unsigned = text.strip_prefix('-').unwrap_or(&text);
        prop_assert!(
            unsigned.chars().all(|c| c.is_ascii_digit() || c == '.'),
            "{} written {}",
            value,
            text
        );
        prop_assert!(significant_digits(&text) <= 4, "{} written {}", value, text);
        // One shape for each number, which `compare.csv` keeps byte for byte: no zero or bare point
        // ends a fraction, and no zero starts a whole part but a lone 0.
        let ends_a_fraction = unsigned.ends_with('0') || unsigned.ends_with('.');
        prop_assert!(!unsigned.contains('.') || !ends_a_fraction, "{} written {}", value, text);
        let leads = unsigned == "0" || unsigned.starts_with("0.") || !unsigned.starts_with('0');
        prop_assert!(leads, "{} written {}", value, text);
        let read: f64 = text.parse().expect("a number");
        if read.is_finite() {
            // Half a unit of the fourth significant digit, at most 5e-4 of the value; and the
            // parse's own rounding: relative for a normal `f64`, and for a subnormal up to half the
            // smallest one's step, allowed as one whole step, the least slack an `f64` can be (half
            // a step is no `f64`: it rounds to 0).
            let within = 5e-4 * value.abs() * (1.0 + 1e-9) + f64::from_bits(1);
            prop_assert!((read - value).abs() <= within, "{} read as {}", value, read);
        } else {
            // Past `f64::MAX`, where no `f64` reads it back: the values that round up to 1.798e308.
            prop_assert_eq!(unsigned, format!("1798{}", zeros(305)), "{}", value);
        }
    }

    #[test]
    fn pairing_splits_the_seeds_into_pairs_of_both_and_runs_of_one(
        a in runs_by_seed(),
        b in runs_by_seed(),
    ) {
        let (fast, slow) = (variant("fast"), variant("slow"));
        let (pairs, unpaired) = pair((&fast, &a), (&slow, &b));
        let of_a: BTreeSet<Seed> = a.keys().copied().collect();
        let of_b: BTreeSet<Seed> = b.keys().copied().collect();

        let paired: Vec<Seed> = pairs.iter().map(|p| p.seed).collect();
        prop_assert!(paired.is_sorted_by(|x, y| x < y), "pairs in seed order, each once");
        prop_assert_eq!(paired.iter().copied().collect::<BTreeSet<_>>(), &of_a & &of_b);
        for p in &pairs {
            prop_assert_eq!((p.variant, p.baseline), (a[&p.seed], b[&p.seed]));
        }

        let alone: Vec<Seed> = unpaired.iter().map(|&(_, seed)| seed).collect();
        prop_assert!(alone.is_sorted_by(|x, y| x < y), "runs of one in seed order, each once");
        prop_assert_eq!(alone.iter().copied().collect::<BTreeSet<_>>(), &of_a ^ &of_b);
        for (name, seed) in &unpaired {
            prop_assert_eq!(name, if of_a.contains(seed) { &fast } else { &slow });
        }

        let runs = pairs.len().saturating_add(unpaired.len());
        prop_assert_eq!(runs, (&of_a | &of_b).len(), "a run of each seed, none twice");
    }
}
