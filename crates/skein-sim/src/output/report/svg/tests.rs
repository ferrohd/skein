// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the plots as SVG: each mark, event, bound and legend entry is in the document, as
//! plotters' SVG backend writes its elements.

use std::time::Duration;

use rstest::rstest;
use skein_common::testing::ms;
use skein_sim_model::plot::{Envelope, EventMark, Share, Step};
use skein_sim_model::scenario::EventKind;
use skein_sim_model::testing::{finite, fraction, threshold};
use skein_sim_model::units::Finite;

use super::*;

fn bucket(start: u64, end: u64) -> Bucket {
    Bucket::of(ms(start), ms(end))
}

/// A timeline of `marks` over 0–60 s, with `bounds`, infinite samples at 40 s and 45 s, link cuts
/// at 20 s and 25 s, which the samples follow, and a restore at 30 s.
fn timeline(marks: Marks, bounds: &[&str]) -> Plot {
    let event = |at, kind, follow| EventMark {
        at: ms(at),
        kind,
        follow,
    };
    Plot::of(
        View::Timeline(Timeline::of(
            (ms(0), ms(60_000)),
            marks,
            vec![ms(40_000), ms(45_000)],
            vec![
                event(20_000, EventKind::LinkCut, Follow::Followed),
                event(25_000, EventKind::LinkCut, Follow::Followed),
                event(30_000, EventKind::LinkRestore, Follow::Other),
            ],
        )),
        bounds.iter().map(|text| threshold(text)).collect(),
    )
}

/// How many times `svg` holds `needle`.
fn count(svg: &str, needle: &str) -> usize {
    svg.matches(needle).count()
}

/// The elements of `svg` that start as `element` and hold each of `attributes`.
fn elements<'a>(svg: &'a str, element: &str, attributes: &[&str]) -> Vec<&'a str> {
    svg.lines()
        .filter(|line| line.starts_with(element))
        .filter(|line| attributes.iter().all(|attribute| line.contains(attribute)))
        .collect()
}

/// The points of a polyline.
fn points(polyline: &str) -> usize {
    polyline
        .split("points=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .map_or(0, |points| points.split_whitespace().count())
}

const SAMPLES_FILL: &str = "fill=\"#0000FF\"";
const FOLLOWED_LINE: &str = "stroke=\"#000000\" stroke-width=\"2\"";
const EVENTS_LINE: &str = "stroke=\"#E68C00\"";
const INFINITE_FILL: &str = "fill=\"#FF00FF\"";
const BOUND_LINE: &str = "stroke=\"#FF0000\" stroke-width=\"2\"";

/// Each of its legend's labels, once, as SVG escapes them.
fn assert_legend(svg: &str, labels: &[&str]) {
    for label in labels {
        assert_eq!(count(svg, &format!("\n{label}\n")), 1, "{label}:\n{svg}");
    }
}

#[test]
fn a_series_points_events_infinite_samples_and_bounds_are_drawn_and_named_in_the_legend() {
    let points: Vec<(Duration, Finite)> = (0..50_u32)
        .map(|i| (ms(u64::from(i) * 1000), finite(f64::from(i % 7) * 0.1)))
        .collect();
    let plot = timeline(Marks::Points(points), &["p(95) < 1.5", "max < 0.5"]);
    let svg = svg(&plot, "reroute", "reroute_s").expect("drawn");
    assert!(
        svg.starts_with("<svg width=\"1000\" height=\"400\""),
        "{svg}"
    );
    assert_eq!(count(&svg, "\nreroute\n"), 1, "the title");
    assert_eq!(count(&svg, "\nreroute_s\n"), 1, "the value axis");
    // Each mark, and its legend's swatch.
    assert_eq!(elements(&svg, "<circle", &[SAMPLES_FILL]).len(), 50 + 1);
    assert_eq!(elements(&svg, "<polyline", &[FOLLOWED_LINE]).len(), 2 + 1);
    assert_eq!(elements(&svg, "<polyline", &[EVENTS_LINE]).len(), 1 + 1);
    assert_eq!(elements(&svg, "<polygon", &[INFINITE_FILL]).len(), 2 + 1);
    assert!(
        elements(&svg, "<polyline", &[BOUND_LINE]).len() > 2,
        "two dashed bounds"
    );
    assert_legend(
        &svg,
        &[
            "link_cut (followed)",
            "other events",
            "each sample",
            "infinite (top edge)",
            "bound: p(95) &lt; 1.5",
            "bound: max &lt; 0.5",
        ],
    );
}

/// The `buckets`-th of 500 equal buckets over 0–60 s, each with its median.
fn envelopes(buckets: impl Iterator<Item = u32>) -> Marks {
    Marks::Envelope(
        buckets
            .map(|i| {
                let bucket = bucket(
                    u64::from(i).saturating_mul(120),
                    u64::from(i).saturating_add(1).saturating_mul(120),
                );
                let median = finite(f64::from(i % 50) / 50.0);
                Envelope::of(bucket, finite(0.0), median, finite(1.0))
            })
            .collect(),
    )
}

/// The points of each line through the buckets' medians.
fn median_lines(svg: &str) -> Vec<usize> {
    let lines = elements(svg, "<polyline", &["stroke=\"#0000FF\" stroke-width=\"1\""]);
    // The legend's swatch is a line of two points from x = 768.
    lines
        .iter()
        .filter(|line| !line.contains("points=\"768,"))
        .map(|line| points(line))
        .collect()
}

#[test]
fn a_bucketed_series_is_a_band_per_bucket_and_a_line_through_their_medians() {
    let svg = svg(&timeline(envelopes(0..500), &[]), "d", "delay_s").expect("drawn");
    let band = "opacity=\"0.25\" fill=\"#0000FF\"";
    assert_eq!(elements(&svg, "<rect", &[band]).len(), 500 + 1);
    assert_eq!(median_lines(&svg), [500], "one line through every median");
    assert_legend(&svg, &["bucket&apos;s min to max", "bucket&apos;s median"]);
}

#[test]
fn a_median_line_breaks_at_buckets_without_samples() {
    // Samples until 12 s and from 24 s: a silence of 12 s between.
    let svg = svg(
        &timeline(envelopes((0..100).chain(200..500)), &[]),
        "d",
        "delay_s",
    )
    .expect("drawn");
    assert_eq!(median_lines(&svg), [100, 300], "no line across the silence");
}

#[test]
fn a_rates_shares_are_a_segment_and_a_dot_per_bucket_on_an_axis_of_shares() {
    let shares: Vec<Share> = (0..300_u32)
        .map(|i| Share {
            bucket: bucket(u64::from(i) * 120, u64::from(i + 1) * 120),
            yes: fraction(if i < 150 { 1.0 } else { 0.5 }),
        })
        .collect();
    let svg = svg(
        &timeline(Marks::Shares(shares), &["rate >= 0.9"]),
        "a",
        "delivered",
    )
    .expect("drawn");
    let segments = elements(
        &svg,
        "<polyline",
        &["stroke=\"#0000FF\" stroke-width=\"2\""],
    );
    assert_eq!(segments.len(), 300);
    assert_eq!(elements(&svg, "<circle", &[SAMPLES_FILL]).len(), 300 + 1);
    assert_eq!(
        count(&svg, "\ndelivered: share of yes\n"),
        1,
        "the value axis"
    );
    assert_legend(
        &svg,
        &["bucket&apos;s share of yes", "bound: rate &gt;= 0.9"],
    );
}

#[test]
fn a_distribution_is_one_line_of_its_steps_from_the_axis_start_to_its_end() {
    let step = |value, at_most| Step {
        value: finite(value),
        at_most: fraction(at_most),
    };
    let steps = vec![step(1.0, 0.2), step(2.0, 0.6), step(3.5, 0.8)];
    let plot = Plot::of(
        View::Distribution(Distribution::of(steps, 1)),
        vec![threshold("max < 30")],
    );
    let svg = svg(&plot, "formed", "formation_s").expect("drawn");
    let lines = elements(
        &svg,
        "<polyline",
        &["stroke=\"#0000FF\" stroke-width=\"2\""],
    );
    // Its start, two points a step, its end; and the legend's swatch.
    assert_eq!(
        lines.iter().map(|line| points(line)).collect::<Vec<_>>(),
        [1 + 2 * 3 + 1, 2]
    );
    assert_eq!(count(&svg, "\nformation_s\n"), 1, "the value axis");
    assert_legend(
        &svg,
        &[
            "share at most each value (1 infinite)",
            "bound: max &lt; 30",
        ],
    );
    assert!(
        elements(&svg, "<polygon", &[INFINITE_FILL]).is_empty(),
        "no marks of infinite samples"
    );
}

#[test]
fn a_series_of_infinite_samples_alone_is_drawn_on_a_unit_axis() {
    let svg = svg(&timeline(Marks::Points(Vec::new()), &[]), "r", "reroute_s").expect("drawn");
    assert_eq!(elements(&svg, "<polygon", &[INFINITE_FILL]).len(), 2 + 1);
    assert_eq!(
        elements(&svg, "<circle", &[SAMPLES_FILL]).len(),
        1,
        "the legend's"
    );
}

#[rstest]
#[case::two_values(vec![1.0, 3.0], 0.9..3.1)]
#[case::values_out_of_order(vec![3.0, 1.0, 2.0], 0.9..3.1)]
#[case::one_value(vec![2.0], 1.0..3.0)]
#[case::a_larger_value(vec![50.0], 45.0..55.0)]
#[case::no_values(vec![], 0.0..1.0)]
#[case::one_finite_value_among_others(vec![f64::INFINITY, 5.0, f64::NAN], 4.0..6.0)]
fn an_axis_holds_its_values_with_a_margin_of_their_spread(
    #[case] values: Vec<f64>,
    #[case] expected: Range<f64>,
) {
    let axis = range(values.iter().copied());
    assert!(
        (axis.start - expected.start).abs() < 1e-12 && (axis.end - expected.end).abs() < 1e-12,
        "{axis:?}, not {expected:?}"
    );
}
