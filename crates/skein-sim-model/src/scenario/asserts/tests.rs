// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of asserts in scenario texts: thresholds, names, and the check against the scenario.

use std::collections::BTreeSet;

use proptest::prelude::*;
use rstest::rstest;
use skein_common::testing::assert_text_forms;

use super::check::Selector;
use super::*;
use crate::scenario::events::EventKind;
use crate::scenario::tests::{errors_by_table, parse, with_tables};
use crate::scenario::values::testing::{broken_word_list, word_list};
use crate::testing::{static_node, threshold};

#[test]
fn every_metric_comparison_and_selector_is_read_by_its_name_and_written_with_it() {
    assert_text_forms::<TrendKind>(&[
        "delay_s",
        "pdv_s",
        "gap_s",
        "reroute_s",
        "throughput_mbps",
        "handshake_s",
        "ttfb_s",
        "ttlb_s",
        "control_pct",
        "flood_pct",
        "busy_pct",
        "formation_s",
        "route_switch_s",
        "route_changes_per_min",
        "peers",
        "channel_mhz",
        "channel_move_s",
        "frames",
        "airtime_pct",
    ]);
    assert_text_forms::<RateKind>(&["delivered", "completed", "looped", "on_channel"]);
    // A metric's name is its trend's or its rate's, read and written as theirs.
    let metrics = (TrendKind::VARIANTS.iter().copied().map(MetricKind::Trend))
        .chain(RateKind::VARIANTS.iter().copied().map(MetricKind::Rate));
    for metric in metrics {
        let text: &'static str = metric.into();
        let of_its_nature = match metric {
            MetricKind::Trend(kind) => kind.to_string(),
            MetricKind::Rate(kind) => kind.to_string(),
        };
        assert_eq!(text, of_its_nature, "{metric:?}");
        assert_eq!(metric.to_string(), text, "{metric:?}");
        assert_eq!(
            format!("{metric:>24}"),
            format!("{text:>24}"),
            "{metric:?}, padded"
        );
        assert_eq!(text.parse::<MetricKind>(), Ok(metric), "{metric:?}");
    }
    assert_eq!(
        "speed".parse::<MetricKind>().map_err(|e| e.to_string()),
        Err("unknown metric \"speed\"".to_owned())
    );
    assert_text_forms::<Comparison>(&["<", "<=", ">", ">=", "=="]);
    assert_text_forms::<Selector>(&[
        "flow",
        "sender",
        "receiver",
        "node",
        "originator",
        "event",
        "band",
        "category",
    ]);
}

#[test]
fn every_comparison_but_equal_is_an_inequality_written_with_its_operator() {
    let inequalities: Vec<(Comparison, String)> = Inequality::VARIANTS
        .iter()
        .map(|&inequality| (Comparison::from(inequality), inequality.to_string()))
        .collect();
    let expected: Vec<(Comparison, String)> = Comparison::VARIANTS
        .iter()
        .filter(|&&comparison| comparison != Comparison::Equal)
        .map(|&comparison| (comparison, comparison.to_string()))
        .collect();
    assert_eq!(inequalities, expected);
    for &comparison in Comparison::VARIANTS {
        assert_eq!(
            comparison.inequality().map(Comparison::from),
            (comparison != Comparison::Equal).then_some(comparison),
            "{comparison}"
        );
    }
}

#[test]
fn a_route_switch_follows_the_events_that_take_a_link_or_a_node_off_routes() {
    for &kind in EventKind::VARIANTS {
        let cause = SwitchCause::of(kind);
        let expected = matches!(
            kind,
            EventKind::LinkCut
                | EventKind::LinkDegrade
                | EventKind::LinkGray
                | EventKind::Crash
                | EventKind::NodeDown
                | EventKind::Reboot
        );
        assert_eq!(cause.is_some(), expected, "{kind}");
        if let Some(cause) = cause {
            assert_eq!((cause.kind(), cause.to_string()), (kind, kind.to_string()));
        }
    }
}

#[rstest]
#[case::as_printed("p(95) < 1.5", "p(95) < 1.5")]
#[case::without_spaces("p(95)<1.5", "p(95) < 1.5")]
#[case::with_spaces_around("  max <= 3 ", "max <= 3")]
#[case::a_rate("rate >= 0.99", "rate >= 0.99")]
#[case::a_mean("avg > 2", "avg > 2")]
#[case::an_exponent("min >= -1e-3", "min >= -0.001")]
#[case::a_median("med == 0", "med == 0")]
#[case::a_count("count == 12", "count == 12")]
#[case::a_fractional_percentile("p(99.9) < 1", "p(99.9) < 1")]
#[case::a_percentile_below_1("p(0.5) < 1", "p(0.5) < 1")]
#[case::spaces_in_a_percentile("p( 50 ) < 1", "p(50) < 1")]
#[case::the_highest_percentile("p(100) <= 30", "p(100) <= 30")]
#[case::a_trailing_zero_in_a_percentile("p(95.250) < 1", "p(95.25) < 1")]
fn a_threshold_reads_as_k6_writes_it_and_prints_back_in_one_form(
    #[case] text: &str,
    #[case] printed: &str,
) {
    let threshold: Threshold = text.parse().unwrap_or_else(|e| panic!("{text:?}: {e}"));
    assert_eq!(threshold.to_string(), printed);
    assert_eq!(printed.parse::<Threshold>(), Ok(threshold), "printed");
}

#[rstest]
#[case::empty("")]
#[case::no_comparison("p(95)")]
#[case::no_aggregation("< 1")]
#[case::no_operator("p(95) 1.5")]
#[case::an_operator_backwards("p(95) =< 1")]
#[case::a_single_equals_sign("p(95) = 1")]
#[case::not_equal("p(95) != 1")]
#[case::not_equal_as_in_sql("p(95) <> 1")]
#[case::no_bound("p(95) < ")]
#[case::a_bound_in_words("p(95) < one")]
#[case::an_infinite_bound("p(95) < inf")]
#[case::a_bound_that_is_not_a_number("p(95) < NaN")]
#[case::p0("p(0) < 1")]
#[case::just_above_p100("p(100.001) < 1")]
#[case::above_p100("p(101) < 1")]
#[case::a_negative_percentile("p(-5) < 1")]
#[case::a_percentile_finer_than_a_thousandth("p(95.1234) < 1")]
#[case::a_percentile_without_its_integer_part("p(.5) < 1")]
#[case::a_percentile_with_a_trailing_point("p(5.) < 1")]
#[case::a_percentile_with_an_exponent("p(1e1) < 1")]
#[case::a_percentile_without_parentheses("p95 < 1")]
#[case::another_name_for_the_mean("mean < 1")]
#[case::a_capitalised_aggregation("AVG < 1")]
#[case::two_comparisons("avg < 1 < 2")]
fn a_threshold_of_another_form_is_refused(#[case] text: &str) {
    assert!(text.parse::<Threshold>().is_err());
}

#[rstest]
#[case::below_a_strict_bound("max < 3", 2.999, true)]
#[case::at_a_strict_bound("max < 3", 3.0, false)]
#[case::at_an_inclusive_bound("max <= 3", 3.0, true)]
#[case::above_an_inclusive_bound("max <= 3", 3.001, false)]
#[case::at_a_strict_lower_bound("rate > 0.5", 0.5, false)]
#[case::above_a_strict_lower_bound("rate > 0.5", 0.501, true)]
#[case::at_an_inclusive_lower_bound("rate >= 0.5", 0.5, true)]
#[case::below_an_inclusive_lower_bound("rate >= 0.5", 0.499, false)]
#[case::equal("count == 3", 3.0, true)]
#[case::not_equal("count == 3", 2.0, false)]
#[case::infinite("max < 30", f64::INFINITY, false)]
fn a_threshold_compares_its_aggregation_with_its_bound(
    #[case] text: &str,
    #[case] value: f64,
    #[case] holds: bool,
) {
    assert_eq!(threshold(text).holds(value), holds);
}

fn percentile(text: &str) -> Percentile {
    text.parse().expect("a percentile")
}

#[rstest]
#[case::the_median_of_one("50", 1, 1)]
#[case::the_median_of_two("50", 2, 1)]
#[case::the_median_of_three("50", 3, 2)]
#[case::the_median_of_four("50", 4, 2)]
#[case::p95_of_20("95", 20, 19)]
#[case::p95_of_21("95", 21, 20)]
#[case::p95_of_100("95", 100, 95)]
#[case::p99_9_of_1000("99.9", 1000, 999)]
#[case::p99_9_of_1001("99.9", 1001, 1000)]
#[case::p100_of_7("100", 7, 7)]
#[case::the_lowest_percentile_of_7("0.001", 7, 1)]
#[case::the_lowest_percentile_of_100_000("0.001", 100_000, 1)]
#[case::the_lowest_percentile_of_100_001("0.001", 100_001, 2)]
fn a_percentiles_nearest_rank_is_the_ceiling_of_its_share_of_the_samples(
    #[case] text: &str,
    #[case] samples: usize,
    #[case] rank: usize,
) {
    assert_eq!(percentile(text).rank(samples), rank);
}

#[test]
fn the_median_is_p50() {
    assert_eq!(Percentile::MEDIAN, percentile("50"));
}

#[rstest]
#[case::the_mean("avg", true, false)]
#[case::the_smallest("min", true, false)]
#[case::the_largest("max", true, false)]
#[case::the_median("med", true, false)]
#[case::a_percentile("p(95)", true, false)]
#[case::the_count("count", true, true)]
#[case::the_rate("rate", false, true)]
fn an_aggregation_applies_to_the_samples_of_its_nature(
    #[case] text: &str,
    #[case] of_a_trend: bool,
    #[case] of_a_rate: bool,
) {
    let aggregation: Aggregation = text.parse().expect("an aggregation");
    let back = |fit: bool| {
        if fit {
            Ok(aggregation)
        } else {
            Err(aggregation)
        }
    };
    assert_eq!(
        TrendAggregation::try_from(aggregation).map(Aggregation::from),
        back(of_a_trend),
        "as one of numbers, and back"
    );
    assert_eq!(
        RateAggregation::try_from(aggregation).map(Aggregation::from),
        back(of_a_rate),
        "as one of yes or no, and back"
    );
}

/// Nodes 1 and 3 with EUDs, 2 without, and a flow of each file kind between 1 and 3, and one
/// without a file yet.
fn base() -> String {
    format!(
        "{}eud = {{ attached = true }}\n{}{}eud = {{ attached = true }}\n\
         [[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = 1\nto = 3\n\
         [[traffic]]\nkind = \"bulk\"\nname = \"s\"\nfrom = 1\nto = 3\n\
         [[traffic]]\nkind = \"bulk\"\nname = \"u\"\nfrom = 3\nto = 1\nprotocol = \"udp\"\n\
         rate_mbps = 1\nsize_b = 1200\n\
         [[traffic]]\nkind = \"tcp_tls\"\nname = \"t\"\nfrom = 1\nto = 3\nevery_s = 5\n\
         size_b = 16384\n\
         [[traffic]]\nkind = \"cot\"\nname = \"c\"\nfrom = [1, 3]\nevery_s = 30\nsize_b = 578\n\
         [[traffic]]\nkind = \"video_source\"\nname = \"v\"\nnode = 1\n\
         [[traffic]]\nkind = \"broadcast\"\nname = \"b\"\nfrom = [1, 3]\nevery_s = 10\nsize_b = 64\n",
        static_node(1, 0.0),
        static_node(2, 100.0),
        static_node(3, 200.0),
    )
}

fn assert_table(fields: &str) -> String {
    format!("[[assert]]\n{fields}\n")
}

/// The fields of an assert of each metric, with what it takes, against [`base`].
const ONE_OF_EACH_METRIC: &[&str] = &[
    "metric = \"delivered\"\nflow = \"c\"\nsender = 1\nthresholds = [\"rate >= 0.99\"]",
    "metric = \"delivered\"\nflow = \"b\"\nsender = 3\nreceiver = 1\nthresholds = [\"rate == 1\"]",
    "metric = \"delay_s\"\nflow = \"p\"\nreceiver = 3\nthresholds = [\"p(95) < 0.1\"]",
    "metric = \"pdv_s\"\nflow = \"u\"\nthresholds = [\"p(99) < 0.05\"]",
    "metric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
    "metric = \"reroute_s\"\nflow = \"p\"\nevent = \"link_cut\"\n\
     thresholds = [\"max < 30\"]",
    "metric = \"throughput_mbps\"\nflow = \"s\"\nthresholds = [\"avg > 1\"]",
    "metric = \"throughput_mbps\"\nflow = \"u\"\nstart_s = 10\nduration_s = 20\n\
     thresholds = [\"min > 0.5\"]",
    "metric = \"completed\"\nflow = \"t\"\nthresholds = [\"rate == 1\", \"count >= 10\"]",
    "metric = \"handshake_s\"\nflow = \"t\"\nthresholds = [\"max < 2\"]",
    "metric = \"ttfb_s\"\nflow = \"t\"\nthresholds = [\"med < 1\"]",
    "metric = \"ttlb_s\"\nflow = \"t\"\nthresholds = [\"p(90) < 3\"]",
    "metric = \"control_pct\"\nband = \"mesh24\"\nthresholds = [\"max < 5\"]",
    "metric = \"flood_pct\"\nthresholds = [\"avg < 1\"]",
    "metric = \"busy_pct\"\nband = \"mesh5\"\nthresholds = [\"p(95) < 50\"]",
    "metric = \"formation_s\"\nthresholds = [\"max <= 30\"]",
    "metric = \"formation_s\"\nnode = 3\nthresholds = [\"max <= 30\"]",
    "metric = \"route_switch_s\"\nevent = \"link_cut\"\nnode = 1\noriginator = 3\n\
     thresholds = [\"p(95) <= 1.5\"]",
    "metric = \"route_switch_s\"\nevent = \"crash\"\nthresholds = [\"max < 30\"]",
    "metric = \"route_changes_per_min\"\noriginator = 2\nthresholds = [\"max <= 2\"]",
    "metric = \"looped\"\noriginator = 3\nthresholds = [\"rate == 0\"]",
    "metric = \"peers\"\nnode = 1\nband = \"mesh5\"\nthresholds = [\"min >= 1\"]",
    "metric = \"on_channel\"\nband = \"mesh5\"\nthresholds = [\"rate == 1\"]",
    "metric = \"channel_mhz\"\nband = \"mesh5\"\nnode = 3\nthresholds = [\"max == 5660\"]",
    "metric = \"channel_move_s\"\nnode = 3\nthresholds = [\"max <= 10\"]",
    "metric = \"frames\"\ncategory = \"fragment\"\nthresholds = [\"max == 0\"]",
    "metric = \"airtime_pct\"\ncategory = \"elp\"\nnode = 1\nband = \"mesh24\"\n\
     thresholds = [\"p(95) < 5\"]",
];

#[test]
fn each_metric_is_built_of_the_kind_its_table_names() {
    let asserts: Vec<String> = ONE_OF_EACH_METRIC
        .iter()
        .copied()
        .map(assert_table)
        .collect();
    let (text, _) = with_tables(&base(), &asserts);
    let scenario = parse(&text).expect("valid");
    let built: Vec<MetricKind> = scenario
        .asserts()
        .iter()
        .map(|assert| assert.metric().kind())
        .collect();
    let named: Vec<MetricKind> = ONE_OF_EACH_METRIC
        .iter()
        .map(|fields| {
            let name = fields
                .strip_prefix("metric = \"")
                .and_then(|rest| rest.split('"').next())
                .expect("a table that starts with its metric");
            name.parse().expect("a metric")
        })
        .collect();
    assert_eq!(built, named);
    let every: BTreeSet<MetricKind> = (TrendKind::VARIANTS.iter().copied().map(MetricKind::Trend))
        .chain(RateKind::VARIANTS.iter().copied().map(MetricKind::Rate))
        .collect();
    assert_eq!(
        built.into_iter().collect::<BTreeSet<_>>(),
        every,
        "every metric"
    );
}

#[rstest]
#[case::one_of_each_metric_as_it_takes(ONE_OF_EACH_METRIC, vec![])]
#[case::a_channel_without_its_band_and_frames_without_their_category(
    &[
        "metric = \"channel_mhz\"\nthresholds = [\"max == 5660\"]",
        "metric = \"frames\"\nband = \"mesh24\"\nthresholds = [\"max == 0\"]",
        "metric = \"airtime_pct\"\nthresholds = [\"max < 5\"]",
    ],
    vec![
        ("selector-needed", 0),
        ("selector-needed", 1),
        ("selector-needed", 2),
    ]
)]
#[case::link_and_airtime_metrics_with_selectors_they_do_not_take(
    &[
        "metric = \"peers\"\noriginator = 2\ncategory = \"elp\"\nthresholds = [\"min >= 1\"]",
        "metric = \"channel_move_s\"\nband = \"mesh5\"\nevent = \"radar\"\n\
         thresholds = [\"max <= 10\"]",
        "metric = \"frames\"\ncategory = \"flood\"\nflow = \"p\"\nthresholds = [\"max < 9\"]",
        "metric = \"busy_pct\"\ncategory = \"flood\"\nnode = 1\nthresholds = [\"max < 9\"]",
    ],
    vec![
        ("selector-not-taken", 0),
        ("selector-not-taken", 0),
        ("selector-not-taken", 1),
        ("selector-not-taken", 1),
        ("selector-not-taken", 2),
        ("selector-not-taken", 3),
        ("selector-not-taken", 3),
    ]
)]
#[case::a_trends_aggregation_of_channels_on_a_channel(
    &["metric = \"on_channel\"\nthresholds = [\"max == 1\"]"],
    vec![("aggregation-not-for-samples", 0)]
)]
#[case::a_route_switch_without_its_event_and_after_one_that_takes_nothing_off_routes(
    &[
        "metric = \"route_switch_s\"\nthresholds = [\"max < 30\"]",
        "metric = \"route_switch_s\"\nevent = \"link_restore\"\nthresholds = [\"max < 30\"]",
        "metric = \"route_switch_s\"\nevent = \"radar\"\nthresholds = [\"max < 30\"]",
    ],
    vec![
        ("no-event", 0),
        ("event-not-taken", 1),
        ("event-not-taken", 2),
    ]
)]
#[case::routing_metrics_with_selectors_they_do_not_take(
    &[
        "metric = \"formation_s\"\nflow = \"p\"\noriginator = 2\nthresholds = [\"max < 30\"]",
        "metric = \"looped\"\nnode = 1\nthresholds = [\"rate == 0\"]",
        "metric = \"route_changes_per_min\"\nevent = \"crash\"\nband = \"mesh5\"\n\
         thresholds = [\"max <= 2\"]",
        "metric = \"route_switch_s\"\nevent = \"crash\"\nsender = 1\nthresholds = [\"max < 30\"]",
        "metric = \"delay_s\"\nflow = \"p\"\nnode = 1\noriginator = 3\nthresholds = [\"max < 1\"]",
    ],
    vec![
        ("selector-not-taken", 0),
        ("selector-not-taken", 0),
        ("selector-not-taken", 1),
        ("selector-not-taken", 2),
        ("selector-not-taken", 2),
        ("selector-not-taken", 3),
        ("selector-not-taken", 4),
        ("selector-not-taken", 4),
    ]
)]
#[case::a_node_or_an_originator_that_is_not_one_of_the_nodes(
    &[
        "metric = \"formation_s\"\nnode = 9\nthresholds = [\"max < 30\"]",
        "metric = \"looped\"\noriginator = 9\nthresholds = [\"rate == 0\"]",
    ],
    vec![("not-a-node", 0), ("not-a-node", 1)]
)]
#[case::a_rates_aggregation_of_a_routing_trend_and_a_trends_of_loops(
    &[
        "metric = \"route_switch_s\"\nevent = \"crash\"\nthresholds = [\"rate == 0\"]",
        "metric = \"looped\"\nthresholds = [\"max == 0\"]",
    ],
    vec![
        ("aggregation-not-for-samples", 0),
        ("aggregation-not-for-samples", 1),
    ]
)]
#[case::a_flow_metric_without_its_flow(
    &["metric = \"delay_s\"\nthresholds = [\"max < 1\"]"], vec![("no-flow", 0)]
)]
#[case::a_flow_the_scenario_lacks(
    &["metric = \"delay_s\"\nflow = \"q\"\nthresholds = [\"max < 1\"]"], vec![("not-a-flow", 0)]
)]
#[case::a_datagram_metric_of_a_stream_sessions_and_a_flow_without_a_file(
    &[
        "metric = \"delivered\"\nflow = \"s\"\nthresholds = [\"rate > 0.9\"]",
        "metric = \"gap_s\"\nflow = \"t\"\nthresholds = [\"max < 1\"]",
        "metric = \"delay_s\"\nflow = \"v\"\nthresholds = [\"max < 1\"]",
    ],
    vec![("wrong-flow", 0), ("wrong-flow", 1), ("wrong-flow", 2)]
)]
#[case::a_session_metric_of_datagrams_and_throughput_of_sessions(
    &[
        "metric = \"completed\"\nflow = \"p\"\nthresholds = [\"rate > 0.9\"]",
        "metric = \"throughput_mbps\"\nflow = \"t\"\nthresholds = [\"avg > 1\"]",
    ],
    vec![("wrong-flow", 0), ("wrong-flow", 1)]
)]
#[case::selectors_a_metric_does_not_take(
    &[
        "metric = \"completed\"\nflow = \"t\"\nsender = 1\nthresholds = [\"rate > 0.9\"]",
        "metric = \"delay_s\"\nflow = \"p\"\nevent = \"link_cut\"\nband = \"mesh24\"\n\
         thresholds = [\"max < 1\"]",
        "metric = \"busy_pct\"\nflow = \"p\"\nreceiver = 3\nthresholds = [\"max < 50\"]",
    ],
    vec![
        ("selector-not-taken", 0),
        ("selector-not-taken", 1),
        ("selector-not-taken", 1),
        ("selector-not-taken", 2),
        ("selector-not-taken", 2),
    ]
)]
#[case::a_reroute_without_its_event(
    &["metric = \"reroute_s\"\nflow = \"p\"\nthresholds = [\"max < 30\"]"], vec![("no-event", 0)]
)]
#[case::a_node_that_is_not_one_of_the_nodes(
    &["metric = \"delay_s\"\nflow = \"p\"\nsender = 9\nthresholds = [\"max < 1\"]"],
    vec![("not-a-node", 0)]
)]
#[case::no_thresholds(
    &["metric = \"delay_s\"\nflow = \"p\"\nthresholds = []"], vec![("no-thresholds", 0)]
)]
#[case::aggregations_of_the_other_nature(
    &[
        "metric = \"delivered\"\nflow = \"p\"\nthresholds = [\"p(95) > 0.9\", \"count > 1\"]",
        "metric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"rate > 0.9\", \"avg < 1\"]",
    ],
    vec![
        ("aggregation-not-for-samples", 0),
        ("aggregation-not-for-samples", 1),
    ]
)]
#[case::a_window_that_starts_at_the_end_of_the_run(
    &["metric = \"delay_s\"\nflow = \"p\"\nstart_s = 60\nthresholds = [\"max < 1\"]"],
    vec![("assert-starts-after-the-end", 0)]
)]
#[case::a_name_given_twice_and_one_taken_by_a_default(
    &[
        "name = \"same\"\nmetric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
        "name = \"same\"\nmetric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 2\"]",
        "metric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
        "name = \"gap-s-3\"\nmetric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
    ],
    vec![("assert-name-taken", 1), ("assert-name-taken", 3)]
)]
fn every_assert_that_cannot_be_judged_is_reported_at_its_table(
    #[case] asserts: &[&str],
    #[case] expected: Vec<(&str, usize)>,
) {
    let asserts: Vec<String> = asserts.iter().copied().map(assert_table).collect();
    let (text, lines) = with_tables(&base(), &asserts);
    assert_eq!(errors_by_table(&text, &lines), expected, "{text}");
}

#[rstest]
#[case::an_unknown_metric("metric = \"delay_ms\"\nflow = \"p\"\nthresholds = [\"max < 1\"]")]
#[case::a_threshold_without_its_comparison(
    "metric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"p(95) 1\"]"
)]
#[case::thresholds_that_are_not_a_list(
    "metric = \"delay_s\"\nflow = \"p\"\nthresholds = \"max < 1\""
)]
#[case::a_name_with_a_capital(
    "name = \"Delay\"\nmetric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]"
)]
#[case::a_flow_with_a_capital("metric = \"delay_s\"\nflow = \"P\"\nthresholds = [\"max < 1\"]")]
#[case::node_0("metric = \"delay_s\"\nflow = \"p\"\nsender = 0\nthresholds = [\"max < 1\"]")]
#[case::a_negative_start(
    "metric = \"delay_s\"\nflow = \"p\"\nstart_s = -1\nthresholds = [\"max < 1\"]"
)]
#[case::a_window_of_no_time(
    "metric = \"delay_s\"\nflow = \"p\"\nduration_s = 0\nthresholds = [\"max < 1\"]"
)]
#[case::an_unknown_event(
    "metric = \"reroute_s\"\nflow = \"p\"\nevent = \"cut\"\nthresholds = [\"max < 1\"]"
)]
#[case::an_unknown_band("metric = \"busy_pct\"\nband = \"mesh6\"\nthresholds = [\"max < 1\"]")]
#[case::an_unknown_key("metric = \"busy_pct\"\nwhen = 3\nthresholds = [\"max < 1\"]")]
#[case::no_metric("flow = \"p\"\nthresholds = [\"max < 1\"]")]
#[case::without_thresholds("metric = \"delay_s\"\nflow = \"p\"")]
#[case::an_unknown_category(
    "metric = \"frames\"\ncategory = \"fragments\"\nthresholds = [\"max == 0\"]"
)]
fn a_value_the_parser_refuses_is_reported_where_it_is(#[case] fields: &str) {
    let (text, lines) = with_tables(&base(), &[assert_table(fields)]);
    assert_eq!(errors_by_table(&text, &lines), [("toml", 0)], "{text}");
}

#[test]
fn an_assert_without_a_name_is_named_by_its_metric_and_position() {
    let tables = [
        "metric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
        "name = \"cut-heals\"\nmetric = \"reroute_s\"\nflow = \"p\"\nevent = \"link_cut\"\n\
         thresholds = [\"max < 30\"]",
        "metric = \"throughput_mbps\"\nflow = \"s\"\nthresholds = [\"avg > 1\"]",
    ]
    .map(assert_table);
    let (text, _) = with_tables(&base(), &tables);
    let asserts = parse(&text).expect("valid").asserts();
    let names: Vec<&str> = asserts.iter().map(|a| a.name().as_str()).collect();
    assert_eq!(names, ["gap-s-1", "cut-heals", "throughput-mbps-3"]);
}

#[test]
fn an_assert_reads_into_its_metric_window_and_thresholds() {
    let tables = [
        "metric = \"reroute_s\"\nflow = \"p\"\nsender = 1\nevent = \"link_cut\"\nstart_s = 5\n\
         duration_s = 30\nthresholds = [\"max < 30\", \"count >= 1\"]",
        "metric = \"busy_pct\"\nthresholds = [\"p(95) < 50\"]",
        "metric = \"formation_s\"\nthresholds = [\"max <= 30\"]",
        "metric = \"route_switch_s\"\nevent = \"link_cut\"\nnode = 1\noriginator = 3\n\
         thresholds = [\"p(95) <= 1.5\"]",
        "metric = \"route_changes_per_min\"\noriginator = 2\nthresholds = [\"max <= 2\"]",
        "metric = \"looped\"\nthresholds = [\"rate == 0\"]",
        "metric = \"peers\"\nband = \"mesh5\"\nthresholds = [\"min >= 1\"]",
        "metric = \"on_channel\"\nnode = 1\nthresholds = [\"rate == 1\"]",
        "metric = \"channel_mhz\"\nband = \"mesh5\"\nthresholds = [\"max == 5660\"]",
        "metric = \"channel_move_s\"\nnode = 3\nthresholds = [\"max <= 10\"]",
        "metric = \"frames\"\ncategory = \"fragment\"\nnode = 1\nband = \"mesh5\"\n\
         thresholds = [\"max == 0\"]",
        "metric = \"airtime_pct\"\ncategory = \"multicast-copy\"\nthresholds = [\"max < 5\"]",
        "metric = \"frames\"\ncategory = \"gossip-flood\"\nthresholds = [\"max == 0\"]",
    ]
    .map(assert_table);
    let (text, _) = with_tables(&base(), &tables);
    let scenario = parse(&text).expect("valid");
    let shown: Vec<String> = scenario.asserts().iter().map(ToString::to_string).collect();
    assert_eq!(
        shown,
        [
            "reroute-s-1: reroute_s of flow p from node 1 after each link_cut, from 5 s for 30 s: \
             max < 30, count >= 1",
            "busy-pct-2: busy_pct of both bands: p(95) < 50",
            "formation-s-3: formation_s of every node: max <= 30",
            "route-switch-s-4: route_switch_s of node 1's routes to node 3 after each link_cut: \
             p(95) <= 1.5",
            "route-changes-per-min-5: route_changes_per_min of every route to node 2: max <= 2",
            "looped-6: looped towards every node: rate == 0",
            "peers-7: peers of every node's mesh5: min >= 1",
            "on-channel-8: on_channel of node 1's interfaces: rate == 1",
            "channel-mhz-9: channel_mhz of every node's mesh5: max == 5660",
            "channel-move-s-10: channel_move_s after each radar on node 3: max <= 10",
            "frames-11: frames of fragment from node 1 on mesh5: max == 0",
            "airtime-pct-12: airtime_pct of multicast-copy on both bands: max < 5",
            "frames-13: frames of gossip-flood on both bands: max == 0",
        ]
    );
    let follows: Vec<Option<EventKind>> = scenario
        .asserts()
        .iter()
        .map(|a| match a.metric() {
            MetricRef::Trend(metric) => metric.follows(),
            MetricRef::Rate(_) => None,
        })
        .collect();
    let (cut, radar) = (Some(EventKind::LinkCut), Some(EventKind::Radar));
    assert_eq!(
        follows,
        [
            cut, None, None, cut, None, None, None, None, None, radar, None, None, None
        ],
        "the samples of reroute_s, route_switch_s and channel_move_s follow events"
    );
}

#[rstest]
#[case::two_words("cut-heals", true)]
#[case::a_letter_and_a_digit("t2", true)]
#[case::one_letter("a", true)]
#[case::a_capital("Cut", false)]
#[case::an_underscore("cut_heals", false)]
#[case::two_hyphens("cut--heals", false)]
#[case::a_leading_hyphen("-cut", false)]
#[case::empty("", false)]
#[case::the_longest(&"a".repeat(251), true)]
#[case::one_byte_too_long(&"a".repeat(252), false)]
fn an_assert_name_is_a_hyphenated_word_list_as_a_flows(#[case] name: &str, #[case] valid: bool) {
    assert_eq!(AssertName::try_from(name.to_owned()).is_ok(), valid);
}

#[test]
fn deserializing_an_assert_name_runs_its_check() {
    assert_eq!(
        serde_json::from_str::<AssertName>(r#""Cut""#).map_err(|e| e.to_string()),
        Err(
            "an assert name is lowercase letters and digits in words joined by single hyphens, at \
             most 251 bytes: \"Cut\""
                .to_owned()
        )
    );
}

#[test]
fn the_longest_assert_names_plot_file_is_a_whole_path_component() {
    let longest = AssertName::try_from("a".repeat(251)).expect("the longest name");
    let file = longest.plot_file_name();
    assert_eq!(file, format!("{}.svg", "a".repeat(251)));
    assert_eq!(file.len(), 255, "NAME_MAX");
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::File::create_new(dir.path().join(&file)).expect("a file of the longest name");
}

proptest! {
    // The longest name is a literal here, not the crate's constant, so a changed constant fails:
    // 251 bytes, a file name's longest less the plot's `.svg`.
    #[test]
    fn an_assert_name_of_words_is_taken_up_to_its_longest_and_written_as_it_reads(
        name in word_list(),
    ) {
        let fits = name.len() <= 251;
        let taken = AssertName::try_from(name.clone()).map(|n| n.to_string());
        prop_assert_eq!(taken.ok(), fits.then_some(name));
    }

    #[test]
    fn a_broken_word_list_is_no_assert_name(name in broken_word_list()) {
        prop_assert!(AssertName::try_from(name.clone()).is_err(), "{}", name);
    }
}
