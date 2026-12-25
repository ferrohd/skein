// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the aggregations, against hand-worked samples and their definitions.

use proptest::prelude::*;
use rstest::rstest;

use super::*;

fn aggregation(text: &str) -> Aggregation {
    text.parse().expect("an aggregation")
}

/// `values` as a series, the n-th at n seconds: a trend.
fn series(values: &[f64]) -> Samples {
    let at = (0_u64..).map(Duration::from_secs);
    Samples::Series(at.zip(values.iter().copied()).collect())
}

/// `values` without times: a trend too.
fn untimed(values: &[f64]) -> Samples {
    Samples::Values(values.to_vec())
}

/// Ten samples, 1 to 10 when sorted.
const ONE_TO_TEN: [f64; 10] = [7.0, 1.0, 10.0, 3.0, 2.0, 9.0, 5.0, 4.0, 6.0, 8.0];

/// `yes` samples that were yes, of `of`.
fn rate(yes: usize, of: usize) -> Samples {
    Samples::Rate(
        (0_u64..)
            .map(Duration::from_secs)
            .zip((0..of).map(|n| n < yes))
            .collect(),
    )
}

// Sorted: 1 2 3 4 5 6 7 8 9 10; nearest ranks of 10 samples: p(50) the 5th, p(90) the 9th,
// p(95) and p(99) the 10th, p(10) the 1st, p(10.001) the 2nd.
#[rstest]
#[case::the_mean("avg", 5.5)]
#[case::the_smallest("min", 1.0)]
#[case::the_largest("max", 10.0)]
#[case::the_median("med", 5.0)]
#[case::p50("p(50)", 5.0)]
#[case::p90("p(90)", 9.0)]
#[case::p95("p(95)", 10.0)]
#[case::p99("p(99)", 10.0)]
#[case::p100("p(100)", 10.0)]
#[case::p10("p(10)", 1.0)]
#[case::just_above_p10("p(10.001)", 2.0)]
#[case::the_lowest_percentile("p(0.001)", 1.0)]
#[case::the_count("count", 10.0)]
fn each_aggregation_of_a_trend_is_its_definitions(
    #[case] text: &str,
    #[case] value: f64,
    #[values(series, untimed)] trend: fn(&[f64]) -> Samples,
) {
    assert_eq!(trend(&ONE_TO_TEN).aggregate(aggregation(text)), Some(value));
}

#[rstest]
fn a_trend_has_no_rate(#[values(series, untimed)] trend: fn(&[f64]) -> Samples) {
    assert_eq!(trend(&ONE_TO_TEN).aggregate(Aggregation::Rate), None);
}

#[rstest]
#[case::the_largest("max", f64::INFINITY)]
#[case::the_smallest("min", 1.0)]
#[case::the_median("med", 2.0)]
#[case::a_percentile_at_it("p(67)", f64::INFINITY)]
#[case::the_mean("avg", f64::INFINITY)]
fn an_infinite_sample_is_the_largest_and_makes_the_mean_infinite(
    #[case] text: &str,
    #[case] value: f64,
    #[values(series, untimed)] trend: fn(&[f64]) -> Samples,
) {
    let samples = trend(&[2.0, f64::INFINITY, 1.0]);
    assert_eq!(samples.aggregate(aggregation(text)), Some(value));
}

#[test]
fn a_rate_is_the_share_of_yes_and_its_count_is_every_sample() {
    let samples = rate(3, 4);
    assert_eq!(samples.aggregate(Aggregation::Rate), Some(0.75));
    assert_eq!(samples.aggregate(Aggregation::Count), Some(4.0));
}

#[rstest]
#[case::the_mean("avg")]
#[case::the_smallest("min")]
#[case::the_largest("max")]
#[case::the_median("med")]
#[case::a_percentile("p(95)")]
fn a_rate_has_no_aggregation_of_a_trend(#[case] text: &str) {
    assert_eq!(rate(3, 4).aggregate(aggregation(text)), None);
}

#[rstest]
#[case::an_empty_series(Samples::Series(Vec::new()))]
#[case::no_values(Samples::Values(Vec::new()))]
#[case::an_empty_rate(rate(0, 0))]
fn no_samples_have_no_aggregation_not_even_a_count(
    #[case] samples: Samples,
    #[values("avg", "min", "max", "med", "p(95)", "count", "rate")] text: &str,
) {
    assert_eq!(samples.count(), 0);
    assert_eq!(samples.aggregate(aggregation(text)), None);
}

/// The nearest-rank percentile as its definition says: the smallest sample that at least N % of
/// the samples are at most.
fn by_definition(values: &[f64], thousandths: u32) -> f64 {
    let n = values.len();
    let mut candidates: Vec<f64> = values.to_vec();
    candidates.sort_by(f64::total_cmp);
    candidates
        .into_iter()
        .find(|&v| {
            let at_most = values.iter().filter(|&&x| x <= v).count();
            // at_most / n >= N / 100, in integers: at_most · 100 000 >= thousandths · n.
            at_most.checked_mul(100_000)
                >= usize::try_from(thousandths).expect("small").checked_mul(n)
        })
        .expect("the largest sample is at most itself")
}

proptest! {
    #[test]
    fn every_percentile_is_the_nearest_rank_by_its_definition(
        values in prop::collection::vec(-1e6_f64..1e6, 1..200),
        thousandths in 1_u32..=100_000,
    ) {
        let text = format!("p({}.{:03})", thousandths / 1000, thousandths % 1000);
        let samples = Samples::Values(values.clone());
        prop_assert_eq!(
            samples.aggregate(aggregation(&text)),
            Some(by_definition(&values, thousandths)),
            "{}", text
        );
    }
}
