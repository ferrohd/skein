// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the plots' data, from hand-made samples.

use proptest::prelude::*;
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
    let event = |at, kind| EventMark { at: ms(at), kind };
    let line = timeline(Some(plot));
    assert_eq!(
        line,
        Timeline {
            start: secs(0),
            end: secs(60),
            marks: Marks::Points(vec![(secs(10), finite(1.25)), (secs(30), finite(0.5))]),
            infinite: vec![secs(20)],
            follows: Some(EventKind::LinkCut),
            events: vec![
                event(10_000, EventKind::LinkCut),
                event(15_000, EventKind::LinkRestore),
                event(20_000, EventKind::LinkCut),
            ],
        }
    );
    let follow: Vec<Follow> = line.events().iter().map(|e| line.follow(e)).collect();
    assert_eq!(
        follow,
        [Follow::Followed, Follow::Other, Follow::Followed],
        "the events of the kind reroute_s follows, link_cut, and no other"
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
    assert_eq!((rate.start(), rate.end()), (secs(1), secs(3)));
    let early = Samples::Rate(YesNo(vec![(ms(500), true)]));
    let rate = timeline(plot(&judged(&run, "arrives", (1, 3), early), &[]));
    assert_eq!((rate.start(), rate.end()), (ms(500), secs(3)));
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

/// Bucket edges are rounded down to a nanosecond, so where a span of nanoseconds is not a multiple
/// of `BUCKETS`, some are drawn a nanosecond early, and on an axis shorter than `BUCKETS`
/// nanoseconds some are empty: a time is in the last bucket that starts at or before it.
#[rstest]
#[case::the_first_nanosecond_of_a_bucket_ending_early(1001, 1, 0, (0, 2))]
#[case::a_nanosecond_at_an_edge_rounded_down(1001, 2, 1, (2, 4))]
#[case::the_end_of_the_axis(1001, 1001, 499, (998, 1001))]
#[case::the_start_of_a_short_axis(100, 0, 4, (0, 1))]
#[case::a_nanosecond_into_a_short_axis(100, 1, 9, (1, 2))]
#[case::an_axis_of_no_length(0, 0, 0, (0, 0))]
fn a_time_is_in_the_last_bucket_that_starts_at_or_before_it(
    #[case] span: u64,
    #[case] offset: u64,
    #[case] expected: u32,
    #[case] (start, end): (u64, u64),
) {
    let from = secs(3);
    let at = |ns: u64| from.saturating_add(Duration::from_nanos(ns));
    let to = at(span);
    let i = bucket_of(at(offset), from, to);
    let drawn = Bucket {
        start: at(start),
        end: at(end),
    };
    assert_eq!((i, bucket(i, from, to)), (expected, drawn));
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

/// A timeline from 0 to 10 s of `marks`, with `infinite` samples and `events`.
fn line_of(marks: Marks, infinite: &[u64], events: &[u64]) -> Timeline {
    let event = |at: &u64| EventMark {
        at: secs(*at),
        kind: EventKind::LinkCut,
    };
    Timeline::of(
        (secs(0), secs(10)),
        marks,
        infinite.iter().copied().map(secs).collect(),
        None,
        events.iter().map(event).collect(),
    )
}

/// A rate's shares in the buckets from `start` to `end` s, each all yes.
fn shares(buckets: &[(u64, u64)]) -> Marks {
    Marks::Shares(
        buckets
            .iter()
            .map(|&(start, end)| Share {
                bucket: Bucket::of(secs(start), secs(end)),
                yes: fraction(1.0),
            })
            .collect(),
    )
}

#[test]
fn a_timeline_by_hand_takes_marks_on_its_axis_in_order() {
    let points = Marks::Points(vec![(secs(0), finite(1.0)), (secs(10), finite(2.0))]);
    let line = line_of(points, &[3, 4], &[5, 5]);
    assert_eq!((line.start(), line.end()), (secs(0), secs(10)));
    let line = line_of(shares(&[(0, 2), (2, 4), (8, 10)]), &[], &[]);
    assert_eq!(line.infinite(), []);
}

#[test]
#[should_panic(expected = "an axis from 2s to 1s")]
fn a_timeline_by_hand_keeps_its_axis_in_order() {
    let _timeline = Timeline::of(
        (secs(2), secs(1)),
        Marks::Points(Vec::new()),
        Vec::new(),
        None,
        Vec::new(),
    );
}

#[test]
#[should_panic(expected = "a point off the axis")]
fn a_timeline_by_hand_keeps_its_points_on_its_axis() {
    let _line = line_of(Marks::Points(vec![(secs(11), finite(1.0))]), &[], &[]);
}

/// A delay series is in arrival order, each sample at its send time: an overtaken datagram's comes
/// after a later one's.
#[test]
fn a_timeline_by_hand_takes_points_out_of_time_order() {
    let points = vec![(secs(2), finite(1.0)), (secs(1), finite(3.0))];
    let line = line_of(Marks::Points(points.clone()), &[], &[]);
    assert_eq!(line.marks(), &Marks::Points(points));
}

/// `events.csv` has a row once its event is done: a power event that took a while comes after a
/// later one.
#[test]
fn a_timeline_by_hand_takes_events_out_of_time_order() {
    let line = line_of(Marks::Points(Vec::new()), &[], &[7, 3]);
    let at: Vec<Duration> = line.events().iter().map(|event| event.at).collect();
    assert_eq!(at, [secs(7), secs(3)]);
}

#[test]
#[should_panic(expected = "a bucket off the axis or overlapping")]
fn a_timeline_by_hand_keeps_its_buckets_apart() {
    let _line = line_of(shares(&[(0, 2), (1, 3)]), &[], &[]);
}

#[test]
#[should_panic(expected = "a bucket off the axis or overlapping")]
fn a_timeline_by_hand_keeps_its_buckets_on_its_axis() {
    let _line = line_of(shares(&[(8, 12)]), &[], &[]);
}

#[test]
#[should_panic(expected = "an infinite sample off the axis, out of order or twice")]
fn a_timeline_by_hand_marks_an_infinite_sample_once() {
    let _line = line_of(Marks::Points(Vec::new()), &[3, 3], &[]);
}

#[test]
#[should_panic(expected = "an infinite sample off the axis, out of order or twice")]
fn a_timeline_by_hand_keeps_its_infinite_samples_in_order() {
    let _line = line_of(Marks::Points(Vec::new()), &[4, 3], &[]);
}

#[test]
#[should_panic(expected = "an event off the axis")]
fn a_timeline_by_hand_keeps_its_events_on_its_axis() {
    let _line = line_of(Marks::Points(Vec::new()), &[], &[11]);
}

#[test]
#[should_panic(expected = "a bucket from 2s to 1s")]
fn a_bucket_by_hand_keeps_its_ends_in_order() {
    let _bucket = Bucket::of(secs(2), secs(1));
}

#[test]
#[should_panic(expected = "a plot draws no count's bound")]
fn a_plot_by_hand_draws_no_counts_bound() {
    let _plot = Plot::of(
        View::Timeline(line_of(Marks::Points(Vec::new()), &[], &[])),
        vec![threshold("count > 3")],
    );
}

#[test]
#[should_panic(expected = "an envelope's smallest, median and largest out of order")]
fn an_envelope_by_hand_keeps_its_median_between_its_ends() {
    let _envelope = Envelope::of(
        Bucket::of(secs(0), secs(1)),
        finite(1.0),
        finite(0.5),
        finite(2.0),
    );
}

#[test]
#[should_panic(expected = "steps by value, their shares rising")]
fn a_distribution_by_hand_keeps_its_steps_by_value() {
    let _distribution = Distribution::of(vec![step(2.0, 0.5), step(1.0, 0.6)], 0);
}

/// An axis of up to about 11 days, some of no time or of a few nanoseconds, and some of up to
/// `u64::MAX / 2` s, where a `Duration` times `BUCKETS` overflows; and two times on it, some at its
/// ends.
fn axis_and_two_times() -> impl Strategy<Value = (Duration, Duration, Duration, Duration)> {
    let from = 0_u128..1_000_000_000_000_000;
    let span = prop_oneof![
        1 => Just(0_u128),
        2 => 1_u128..2_000,
        4 => 0_u128..1_000_000_000_000_000,
        1 => 0..=Duration::from_secs(u64::MAX / 2).as_nanos(),
    ];
    (from, span).prop_flat_map(|(from, span)| {
        let at = move |offset: u128| nanos(from.saturating_add(offset));
        let time = move || prop_oneof![1 => Just(0), 1 => Just(span), 3 => 0..=span].prop_map(at);
        (Just(at(0)), Just(at(span)), time(), time())
    })
}

/// `n` nanoseconds, as a `Duration`.
#[track_caller]
fn nanos(n: u128) -> Duration {
    const PER_SECOND: u128 = 1_000_000_000;
    let seconds = u64::try_from(n / PER_SECOND).expect("within a Duration");
    Duration::new(
        seconds,
        u32::try_from(n % PER_SECOND).expect("under a second"),
    )
}

proptest! {
    #[test]
    fn a_time_on_the_axis_is_in_one_of_the_buckets_and_a_later_one_never_in_an_earlier(
        (from, to, t, u) in axis_and_two_times(),
    ) {
        let (early, late) = (t.min(u), t.max(u));
        prop_assert!(bucket_of(early, from, to) < BUCKETS);
        prop_assert!(bucket_of(late, from, to) < BUCKETS);
        prop_assert!(bucket_of(early, from, to) <= bucket_of(late, from, to));
    }

    #[test]
    fn a_time_on_the_axis_lies_within_the_bucket_drawn_for_it(
        (from, to, t, _) in axis_and_two_times(),
    ) {
        let i = bucket_of(t, from, to);
        let drawn = bucket(i, from, to);
        // `to` is in the bucket that ends there: the last, or on an axis of no length any.
        let holds = drawn.start() <= t && (t < drawn.end() || t == to && drawn.end() == to);
        prop_assert!(holds, "{:?} in bucket {}, {:?}", t, i, drawn);
    }
}
