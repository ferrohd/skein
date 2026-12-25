// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the aggregations, against hand-worked samples and their definitions.

use proptest::prelude::*;

use super::*;

fn aggregation(text: &str) -> Aggregation {
    text.parse().expect("an aggregation")
}

/// `values` as a series, the n-th at n seconds, and as values without times: a trend either way.
fn trends(values: &[f64]) -> [Samples; 2] {
    let at = (0_u64..).map(Duration::from_secs);
    [
        Samples::Series(at.zip(values.iter().copied()).collect()),
        Samples::Values(values.to_vec()),
    ]
}

/// `yes` samples that were yes, of `of`.
fn rate(yes: usize, of: usize) -> Samples {
    Samples::Rate(
        (0_u64..)
            .map(Duration::from_secs)
            .zip((0..of).map(|n| n < yes))
            .collect(),
    )
}

#[test]
fn each_aggregation_of_a_trend_is_its_definitions() {
    // Sorted: 1 2 3 4 5 6 7 8 9 10; nearest ranks of 10 samples: p(50) the 5th, p(90) the 9th,
    // p(95) and p(99) the 10th, p(10) the 1st, p(10.001) the 2nd.
    for samples in trends(&[7.0, 1.0, 10.0, 3.0, 2.0, 9.0, 5.0, 4.0, 6.0, 8.0]) {
        each_aggregation_is(&samples);
        assert_eq!(
            samples.aggregate(Aggregation::Rate),
            None,
            "rate of a trend"
        );
    }
}

fn each_aggregation_is(samples: &Samples) {
    for (text, value) in [
        ("avg", 5.5),
        ("min", 1.0),
        ("max", 10.0),
        ("med", 5.0),
        ("p(50)", 5.0),
        ("p(90)", 9.0),
        ("p(95)", 10.0),
        ("p(99)", 10.0),
        ("p(100)", 10.0),
        ("p(10)", 1.0),
        ("p(10.001)", 2.0),
        ("p(0.001)", 1.0),
        ("count", 10.0),
    ] {
        assert_eq!(
            samples.aggregate(aggregation(text)),
            Some(value),
            "{text} of {samples:?}"
        );
    }
}

#[test]
fn an_infinite_sample_is_the_largest_and_makes_the_mean_infinite() {
    for samples in trends(&[2.0, f64::INFINITY, 1.0]) {
        for (text, value) in [
            ("max", f64::INFINITY),
            ("min", 1.0),
            ("med", 2.0),
            ("p(67)", f64::INFINITY),
            ("avg", f64::INFINITY),
        ] {
            assert_eq!(
                samples.aggregate(aggregation(text)),
                Some(value),
                "{text} of {samples:?}"
            );
        }
    }
}

#[test]
fn a_rate_is_the_share_of_yes_and_its_count_is_every_sample() {
    let samples = rate(3, 4);
    assert_eq!(samples.aggregate(Aggregation::Rate), Some(0.75));
    assert_eq!(samples.aggregate(Aggregation::Count), Some(4.0));
    for text in ["avg", "min", "max", "med", "p(95)"] {
        assert_eq!(
            samples.aggregate(aggregation(text)),
            None,
            "{text} of a rate"
        );
    }
}

#[test]
fn no_samples_have_no_aggregation_not_even_a_count() {
    for samples in [
        Samples::Series(Vec::new()),
        Samples::Values(Vec::new()),
        rate(0, 0),
    ] {
        assert_eq!(samples.count(), 0);
        for text in ["avg", "min", "max", "med", "p(95)", "count", "rate"] {
            assert_eq!(
                samples.aggregate(aggregation(text)),
                None,
                "{text} of {samples:?}"
            );
        }
    }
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
