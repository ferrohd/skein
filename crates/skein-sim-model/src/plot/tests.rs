// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the plots' data, from hand-made samples.

use rstest::rstest;
use skein_common::testing::{ms, node_id};

use super::*;
use crate::ids::Link;
use crate::scenario::{Acted, Bounded, Run, Scenario};
use crate::testing::{finite, fraction, played, static_node, threshold};
use crate::verdict::test_support::Samples;
use crate::verdict::{Window, verdicts};

/// Nodes 1 and 3 with EUDs, a probe between them, and an assert of each kind of samples:
/// `reroute_s` after link cuts (a series that follows events), `delivered` (a rate) and
/// `formation_s` (values without a time).
fn run() -> Run {
    let node = |n: u8| static_node(n, f64::from(n) * 100.0) + "eud = { attached = true }\n";
    let text = format!(
        "name = \"plots\"\nduration_s = 600\nseed = 1\n{}{}\
         [[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = 1\nto = 3\n\
         [[assert]]\nname = \"reroute\"\nmetric = \"reroute_s\"\nflow = \"p\"\nevent = \"link_cut\"\n\
         thresholds = [\"p(95) < 1.5\", \"count > 0\", \"max < 30\"]\n\
         [[assert]]\nname = \"arrives\"\nmetric = \"delivered\"\nflow = \"p\"\n\
         thresholds = [\"rate >= 0.9\"]\n\
         [[assert]]\nname = \"formed\"\nmetric = \"formation_s\"\nthresholds = [\"max < 30\"]\n",
        node(1),
        node(3),
    );
    Scenario::from_text(&text)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_default_run()
}

/// The judgement over `[start, end)` s of the run's assert named `name` whose metric's samples are
/// of the nature of `samples`, with them.
fn judged<'r>(
    run: &'r Run,
    name: &str,
    (start, end): (u64, u64),
    samples: Samples,
) -> Judgement<'r> {
    let mut named = run
        .asserts()
        .iter()
        .filter(|assert| assert.name().as_str() == name);
    let window = Window {
        start: secs(start),
        end: secs(end),
    };
    let found = match samples {
        Samples::Trend(samples) => named
            .find_map(|assert| match assert.bounded() {
                Bounded::Trend { metric, thresholds } => Some((assert, metric, thresholds)),
                Bounded::Rate { .. } => None,
            })
            .map(|(assert, metric, thresholds)| Judgement {
                assert,
                window,
                verdicts: verdicts(thresholds, |a| samples.aggregate(a)),
                judged: Judged::Trend { metric, samples },
            }),
        Samples::Rate(samples) => named
            .find_map(|assert| match assert.bounded() {
                Bounded::Rate { metric, thresholds } => Some((assert, metric, thresholds)),
                Bounded::Trend { .. } => None,
            })
            .map(|(assert, metric, thresholds)| Judgement {
                assert,
                window,
                verdicts: verdicts(thresholds, |a| samples.aggregate(a)),
                judged: Judged::Rate { metric, samples },
            }),
    };
    found.expect("an assert of the run of the samples' nature")
}

/// Whole seconds: the buckets' times, counted in them (`secs(i)`), not the shared `testing::secs`
/// of any number of seconds.
fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// An event of `kind` at `t` ms on link 1–3.
fn event(t: u64, kind: EventKind) -> PlayedEvent {
    played(
        ms(t),
        kind,
        Acted::Link(Link::new(node_id(1), node_id(3)).expect("two nodes")),
        None,
    )
}

fn timeline(plot: Option<Plot>) -> Timeline {
    match plot.map(|plot| plot.view) {
        Some(View::Timeline(timeline)) => timeline,
        other => panic!("a timeline: {other:?}"),
    }
}

#[test]
fn a_short_series_is_its_points_with_its_infinite_ones_once_and_every_event_on_its_axis() {
    let run = run();
    let samples = Samples::Trend(Numbers::Series(vec![
        (secs(10), 1.25),
        (secs(20), f64::INFINITY),
        (secs(20), f64::INFINITY),
        (secs(30), 0.5),
    ]));
    let events = [
        event(10_000, EventKind::LinkCut),
        event(15_000, EventKind::LinkRestore),
        event(20_000, EventKind::LinkCut),
        // After the window's end.
        event(70_000, EventKind::LinkCut),
    ];
    let plot = plot(&judged(&run, "reroute", (0, 60), samples), &events).expect("samples");
    assert_eq!(
        plot.bounds,
        [threshold("p(95) < 1.5"), threshold("max < 30")],
        "every threshold but count's"
    );
    let followed = |at, kind| EventMark {
        at: ms(at),
        kind,
        follow: if kind == EventKind::LinkCut {
            Follow::Followed
        } else {
            Follow::Other
        },
    };
    assert_eq!(
        timeline(Some(plot)),
        Timeline {
            from: secs(0),
            to: secs(60),
            marks: Marks::Points(vec![(secs(10), finite(1.25)), (secs(30), finite(0.5))]),
            infinite: vec![secs(20)],
            events: vec![
                followed(10_000, EventKind::LinkCut),
                followed(15_000, EventKind::LinkRestore),
                followed(20_000, EventKind::LinkCut),
            ],
        }
    );
}

#[test]
fn a_series_of_more_than_the_points_is_each_buckets_smallest_median_and_largest() {
    let run = run();
    // One sample each 0.25 s over [0, 500) s, 0, 1, 2 and 3 in each second: each 1-s bucket's
    // median is its 2nd smallest.
    let series = |n: u64| {
        Samples::Trend(Numbers::Series(
            (0..n)
                .map(|i| (ms(250 * i), f64::from(u32::try_from(i % 4).expect("small"))))
                .collect(),
        ))
    };
    let at_most = timeline(plot(&judged(&run, "reroute", (0, 500), series(1000)), &[]));
    assert!(
        matches!(&at_most.marks, Marks::Points(points) if points.len() == POINTS_MAX),
        "{POINTS_MAX} samples are points"
    );
    let bucketed = timeline(plot(&judged(&run, "reroute", (0, 500), series(2000)), &[]));
    let Marks::Envelope(buckets) = &bucketed.marks else {
        panic!(
            "more than {POINTS_MAX} samples are bucketed: {:?}",
            bucketed.marks
        );
    };
    assert_eq!(buckets.len(), 500);
    for (i, envelope) in (0_u64..).zip(buckets) {
        assert_eq!(
            *envelope,
            Envelope {
                bucket: Bucket {
                    start: secs(i),
                    end: secs(i + 1)
                },
                min: finite(0.0),
                median: finite(1.0),
                max: finite(3.0),
            },
            "bucket {i}"
        );
    }
}

#[test]
fn a_rate_is_its_share_of_yes_in_each_bucket_that_holds_samples() {
    let run = run();
    // [0, 50) s: buckets of 0.1 s.
    let samples = Samples::Rate(YesNo(vec![
        (ms(50), true),
        (ms(60), false),
        (ms(99), true),
        (ms(10_000), true),
        // The window's end is in the last bucket.
        (secs(50), false),
    ]));
    let rate = timeline(plot(&judged(&run, "arrives", (0, 50), samples), &[]));
    let share = |start, end, yes| Share {
        bucket: Bucket {
            start: ms(start),
            end: ms(end),
        },
        yes: fraction(yes),
    };
    assert_eq!(
        rate.marks,
        Marks::Shares(vec![
            share(0, 100, 2.0 / 3.0),
            share(10_000, 10_100, 1.0),
            share(49_900, 50_000, 0.0),
        ])
    );
    assert_eq!(rate.infinite, []);
}

#[test]
fn a_time_axis_takes_in_a_sample_outside_its_window() {
    let run = run();
    // A second's sample at its start, before the window that starts within it.
    let samples = Samples::Rate(YesNo(vec![(secs(1), true), (secs(2), true)]));
    let rate = timeline(plot(&judged(&run, "arrives", (1, 3), samples), &[]));
    assert_eq!((rate.from, rate.to), (secs(1), secs(3)));
    let early = Samples::Rate(YesNo(vec![(ms(500), true)]));
    let rate = timeline(plot(&judged(&run, "arrives", (1, 3), early), &[]));
    assert_eq!((rate.from, rate.to), (ms(500), secs(3)));
}

#[test]
fn values_without_a_time_are_their_distribution_and_end_below_one_by_their_infinite_share() {
    let run = run();
    let samples = Samples::Trend(Numbers::Values(vec![3.0, 1.0, 2.0, 2.0, f64::INFINITY]));
    let plot = plot(&judged(&run, "formed", (0, 60), samples), &[]).expect("samples");
    assert_eq!(
        plot.view,
        View::Distribution(Distribution {
            steps: vec![step(1.0, 0.2), step(2.0, 0.6), step(3.0, 0.8)],
            infinite: 1,
        })
    );
    assert_eq!(plot.bounds, [threshold("max < 30")]);
}

#[test]
fn a_distribution_of_more_than_the_points_steps_at_equally_spaced_nearest_ranks() {
    let run = run();
    let values: Vec<f64> = (1..=2000_u32).map(f64::from).collect();
    let plot = plot(
        &judged(
            &run,
            "formed",
            (0, 60),
            Samples::Trend(Numbers::Values(values)),
        ),
        &[],
    );
    let Some(View::Distribution(distribution)) = plot.map(|plot| plot.view) else {
        panic!("a distribution");
    };
    // The k-th of 500 steps at rank ⌈k·2000/500⌉ = 4k.
    let expected: Vec<Step> = (1..=500_u32)
        .map(|k| step(f64::from(4 * k), f64::from(4 * k) / 2000.0))
        .collect();
    assert_eq!(distribution.steps, expected);
}

#[rstest]
#[case::a_series("reroute", Samples::Trend(Numbers::Series(Vec::new())))]
#[case::a_rate("arrives", Samples::Rate(YesNo(Vec::new())))]
#[case::values_without_a_time("formed", Samples::Trend(Numbers::Values(Vec::new())))]
fn an_assert_without_samples_has_no_plot(#[case] name: &str, #[case] samples: Samples) {
    let run = run();
    assert_eq!(plot(&judged(&run, name, (0, 60), samples), &[]), None);
}

#[test]
fn the_buckets_tile_the_axis_and_hold_its_ends() {
    let (from, to) = (secs(3), ms(10_500));
    assert_eq!(bucket_of(from, from, to), 0);
    assert_eq!(bucket_of(secs(1), from, to), 0, "before the axis");
    assert_eq!(bucket_of(to, from, to), BUCKETS - 1, "its end");
    assert_eq!(bucket_of(secs(60), from, to), BUCKETS - 1, "after the axis");
    assert_eq!(bucket(0, from, to).start, from);
    assert_eq!(bucket(BUCKETS - 1, from, to).end, to);
    for i in 1..BUCKETS {
        assert_eq!(
            bucket(i - 1, from, to).end,
            bucket(i, from, to).start,
            "{i}"
        );
        let start = bucket(i, from, to).start;
        assert_eq!(bucket_of(start, from, to), i, "bucket {i} holds its start");
    }
    assert_eq!(bucket_of(secs(5), from, from), 0, "an axis of no length");
}

/// The step at `value`, at most `at_most` of the samples.
fn step(value: f64, at_most: f64) -> Step {
    Step {
        value: finite(value),
        at_most: fraction(at_most),
    }
}

#[test]
#[should_panic(expected = "an axis from")]
fn a_timeline_by_hand_keeps_its_axis_in_order() {
    let _timeline = Timeline::of(
        (secs(2), secs(1)),
        Marks::Points(Vec::new()),
        Vec::new(),
        Vec::new(),
    );
}

#[test]
#[should_panic(expected = "≤")]
fn an_envelope_by_hand_keeps_its_median_between_its_ends() {
    let _envelope = Envelope::of(
        Bucket::of(secs(0), secs(1)),
        finite(1.0),
        finite(0.5),
        finite(2.0),
    );
}

#[test]
#[should_panic(expected = "steps by value")]
fn a_distribution_by_hand_keeps_its_steps_by_value() {
    let _distribution = Distribution::of(vec![step(2.0, 0.5), step(1.0, 0.6)], 0);
}
