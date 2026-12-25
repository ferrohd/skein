// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of asserts in scenario texts: thresholds, names, and the check against the scenario.

use skein_common::name::assert_text_forms;

use super::check::Selector;
use super::*;
use crate::scenario::events::EventKind;
use crate::scenario::tests::{errors_by_table, parse, with_tables};
use crate::testing::static_node;

#[test]
fn every_metric_comparison_and_selector_is_read_by_its_name_and_written_with_it() {
    assert_text_forms::<MetricKind>(&[
        "delivered",
        "delay_s",
        "pdv_s",
        "gap_s",
        "reroute_s",
        "throughput_mbps",
        "completed",
        "handshake_s",
        "ttfb_s",
        "ttlb_s",
        "control_pct",
        "flood_pct",
        "busy_pct",
        "formation_s",
        "route_switch_s",
        "route_changes_per_min",
        "looped",
        "peers",
        "on_channel",
        "channel_mhz",
        "channel_move_s",
        "frames",
        "airtime_pct",
    ]);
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
fn a_route_switch_follows_the_events_that_take_a_link_or_a_node_off_routes() {
    for &kind in EventKind::VARIANTS {
        let cause = SwitchCause::of(kind);
        let expected = matches!(
            kind,
            EventKind::LinkCut
                | EventKind::LinkDegrade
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

#[test]
fn a_threshold_reads_as_k6_writes_it_and_prints_back_in_one_form() {
    for (text, printed) in [
        ("p(95) < 1.5", "p(95) < 1.5"),
        ("p(95)<1.5", "p(95) < 1.5"),
        ("  max <= 3 ", "max <= 3"),
        ("rate >= 0.99", "rate >= 0.99"),
        ("avg > 2", "avg > 2"),
        ("min >= -1e-3", "min >= -0.001"),
        ("med == 0", "med == 0"),
        ("count == 12", "count == 12"),
        ("p(99.9) < 1", "p(99.9) < 1"),
        ("p(0.5) < 1", "p(0.5) < 1"),
        ("p( 50 ) < 1", "p(50) < 1"),
        ("p(100) <= 30", "p(100) <= 30"),
        ("p(95.250) < 1", "p(95.25) < 1"),
    ] {
        let threshold: Threshold = text.parse().unwrap_or_else(|e| panic!("{text:?}: {e}"));
        assert_eq!(threshold.to_string(), printed, "{text:?}");
        assert_eq!(printed.parse::<Threshold>(), Ok(threshold), "{printed:?}");
    }
}

#[test]
fn a_threshold_of_another_form_is_refused() {
    for text in [
        "",
        "p(95)",
        "< 1",
        "p(95) 1.5",
        "p(95) =< 1",
        "p(95) = 1",
        "p(95) != 1",
        "p(95) <> 1",
        "p(95) < ",
        "p(95) < one",
        "p(95) < inf",
        "p(95) < NaN",
        "p(0) < 1",
        "p(100.001) < 1",
        "p(101) < 1",
        "p(-5) < 1",
        "p(95.1234) < 1",
        "p(.5) < 1",
        "p(5.) < 1",
        "p(1e1) < 1",
        "p95 < 1",
        "mean < 1",
        "AVG < 1",
        "avg < 1 < 2",
    ] {
        assert!(text.parse::<Threshold>().is_err(), "{text:?}");
    }
}

#[test]
fn a_threshold_compares_its_aggregation_with_its_bound() {
    for (text, value, holds) in [
        ("max < 3", 2.999, true),
        ("max < 3", 3.0, false),
        ("max <= 3", 3.0, true),
        ("max <= 3", 3.001, false),
        ("rate > 0.5", 0.5, false),
        ("rate > 0.5", 0.501, true),
        ("rate >= 0.5", 0.5, true),
        ("rate >= 0.5", 0.499, false),
        ("count == 3", 3.0, true),
        ("count == 3", 2.0, false),
        ("max < 30", f64::INFINITY, false),
    ] {
        let threshold: Threshold = text.parse().expect("a threshold");
        assert_eq!(threshold.holds(value), holds, "{text} with {value}");
    }
}

#[test]
fn a_percentiles_nearest_rank_is_the_ceiling_of_its_share_of_the_samples() {
    let p = |text: &str| text.parse::<Percentile>().expect("a percentile");
    for (percentile, samples, rank) in [
        ("50", 1, 1),
        ("50", 2, 1),
        ("50", 3, 2),
        ("50", 4, 2),
        ("95", 20, 19),
        ("95", 21, 20),
        ("95", 100, 95),
        ("99.9", 1000, 999),
        ("99.9", 1001, 1000),
        ("100", 7, 7),
        ("0.001", 7, 1),
        ("0.001", 100_000, 1),
        ("0.001", 100_001, 2),
    ] {
        assert_eq!(
            p(percentile).rank(samples),
            rank,
            "p({percentile}) of {samples} samples"
        );
    }
    assert_eq!(Percentile::MEDIAN, p("50"));
}

#[test]
fn an_aggregation_applies_to_the_samples_of_its_nature() {
    let trend = ["avg", "min", "max", "med", "p(95)", "count"];
    let rate = ["rate", "count"];
    for text in ["avg", "min", "max", "med", "p(95)", "count", "rate"] {
        let aggregation: Aggregation = text.parse().expect("an aggregation");
        assert_eq!(
            Nature::Trend.takes(aggregation),
            trend.contains(&text),
            "{text} of a trend"
        );
        assert_eq!(
            Nature::Rate.takes(aggregation),
            rate.contains(&text),
            "{text} of a rate"
        );
    }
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
         [[traffic]]\nkind = \"video_source\"\nname = \"v\"\nnode = 1\n",
        static_node(1, 0.0),
        static_node(2, 100.0),
        static_node(3, 200.0),
    )
}

fn assert_table(fields: &str) -> String {
    format!("[[assert]]\n{fields}\n")
}

/// A table row: case, asserts, and the expected problems as (label, index of the assert).
type Case = (&'static str, Vec<String>, Vec<(&'static str, usize)>);

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one table with a row per way for an assert to be judged or not"
)]
fn every_assert_that_cannot_be_judged_is_reported_at_its_table() {
    let cases: Vec<Case> = vec![
        (
            "one of each metric, as it takes",
            [
                "metric = \"delivered\"\nflow = \"c\"\nsender = 1\nthresholds = [\"rate >= 0.99\"]",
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
            ]
            .map(assert_table)
            .to_vec(),
            vec![],
        ),
        (
            "a channel without its band, and frames without their category",
            [
                "metric = \"channel_mhz\"\nthresholds = [\"max == 5660\"]",
                "metric = \"frames\"\nband = \"mesh24\"\nthresholds = [\"max == 0\"]",
                "metric = \"airtime_pct\"\nthresholds = [\"max < 5\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![
                ("selector-needed", 0),
                ("selector-needed", 1),
                ("selector-needed", 2),
            ],
        ),
        (
            "link and airtime metrics with selectors they do not take",
            [
                "metric = \"peers\"\noriginator = 2\ncategory = \"elp\"\nthresholds = [\"min >= 1\"]",
                "metric = \"channel_move_s\"\nband = \"mesh5\"\nevent = \"radar\"\n\
                 thresholds = [\"max <= 10\"]",
                "metric = \"frames\"\ncategory = \"flood\"\nflow = \"p\"\nthresholds = [\"max < 9\"]",
                "metric = \"busy_pct\"\ncategory = \"flood\"\nnode = 1\nthresholds = [\"max < 9\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![
                ("selector-not-taken", 0),
                ("selector-not-taken", 0),
                ("selector-not-taken", 1),
                ("selector-not-taken", 1),
                ("selector-not-taken", 2),
                ("selector-not-taken", 3),
                ("selector-not-taken", 3),
            ],
        ),
        (
            "a trend's aggregation of channels on a channel",
            vec![assert_table(
                "metric = \"on_channel\"\nthresholds = [\"max == 1\"]",
            )],
            vec![("aggregation-not-for-samples", 0)],
        ),
        (
            "a route switch without its event, and after one that takes nothing off routes",
            [
                "metric = \"route_switch_s\"\nthresholds = [\"max < 30\"]",
                "metric = \"route_switch_s\"\nevent = \"link_restore\"\nthresholds = [\"max < 30\"]",
                "metric = \"route_switch_s\"\nevent = \"radar\"\nthresholds = [\"max < 30\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![
                ("no-event", 0),
                ("event-not-taken", 1),
                ("event-not-taken", 2),
            ],
        ),
        (
            "routing metrics with selectors they do not take",
            [
                "metric = \"formation_s\"\nflow = \"p\"\noriginator = 2\nthresholds = [\"max < 30\"]",
                "metric = \"looped\"\nnode = 1\nthresholds = [\"rate == 0\"]",
                "metric = \"route_changes_per_min\"\nevent = \"crash\"\nband = \"mesh5\"\n\
                 thresholds = [\"max <= 2\"]",
                "metric = \"route_switch_s\"\nevent = \"crash\"\nsender = 1\nthresholds = [\"max < 30\"]",
                "metric = \"delay_s\"\nflow = \"p\"\nnode = 1\noriginator = 3\nthresholds = [\"max < 1\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![
                ("selector-not-taken", 0),
                ("selector-not-taken", 0),
                ("selector-not-taken", 1),
                ("selector-not-taken", 2),
                ("selector-not-taken", 2),
                ("selector-not-taken", 3),
                ("selector-not-taken", 4),
                ("selector-not-taken", 4),
            ],
        ),
        (
            "a node or an originator that is not one of the [[nodes]]",
            [
                "metric = \"formation_s\"\nnode = 9\nthresholds = [\"max < 30\"]",
                "metric = \"looped\"\noriginator = 9\nthresholds = [\"rate == 0\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![("not-a-node", 0), ("not-a-node", 1)],
        ),
        (
            "a rate's aggregation of a routing trend, and a trend's of loops",
            [
                "metric = \"route_switch_s\"\nevent = \"crash\"\nthresholds = [\"rate == 0\"]",
                "metric = \"looped\"\nthresholds = [\"max == 0\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![
                ("aggregation-not-for-samples", 0),
                ("aggregation-not-for-samples", 1),
            ],
        ),
        (
            "a flow metric without its flow",
            vec![assert_table(
                "metric = \"delay_s\"\nthresholds = [\"max < 1\"]",
            )],
            vec![("no-flow", 0)],
        ),
        (
            "a flow the scenario lacks",
            vec![assert_table(
                "metric = \"delay_s\"\nflow = \"q\"\nthresholds = [\"max < 1\"]",
            )],
            vec![("not-a-flow", 0)],
        ),
        (
            "a datagram metric of a stream, sessions, and a flow without a file",
            [
                "metric = \"delivered\"\nflow = \"s\"\nthresholds = [\"rate > 0.9\"]",
                "metric = \"gap_s\"\nflow = \"t\"\nthresholds = [\"max < 1\"]",
                "metric = \"delay_s\"\nflow = \"v\"\nthresholds = [\"max < 1\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![("wrong-flow", 0), ("wrong-flow", 1), ("wrong-flow", 2)],
        ),
        (
            "a session metric of datagrams, and throughput of sessions",
            [
                "metric = \"completed\"\nflow = \"p\"\nthresholds = [\"rate > 0.9\"]",
                "metric = \"throughput_mbps\"\nflow = \"t\"\nthresholds = [\"avg > 1\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![("wrong-flow", 0), ("wrong-flow", 1)],
        ),
        (
            "selectors a metric does not take",
            [
                "metric = \"completed\"\nflow = \"t\"\nsender = 1\nthresholds = [\"rate > 0.9\"]",
                "metric = \"delay_s\"\nflow = \"p\"\nevent = \"link_cut\"\nband = \"mesh24\"\n\
                 thresholds = [\"max < 1\"]",
                "metric = \"busy_pct\"\nflow = \"p\"\nreceiver = 3\nthresholds = [\"max < 50\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![
                ("selector-not-taken", 0),
                ("selector-not-taken", 1),
                ("selector-not-taken", 1),
                ("selector-not-taken", 2),
                ("selector-not-taken", 2),
            ],
        ),
        (
            "a reroute without its event",
            vec![assert_table(
                "metric = \"reroute_s\"\nflow = \"p\"\nthresholds = [\"max < 30\"]",
            )],
            vec![("no-event", 0)],
        ),
        (
            "a node that is not one of the [[nodes]]",
            vec![assert_table(
                "metric = \"delay_s\"\nflow = \"p\"\nsender = 9\nthresholds = [\"max < 1\"]",
            )],
            vec![("not-a-node", 0)],
        ),
        (
            "no thresholds",
            vec![assert_table(
                "metric = \"delay_s\"\nflow = \"p\"\nthresholds = []",
            )],
            vec![("no-thresholds", 0)],
        ),
        (
            "aggregations of the other nature",
            [
                "metric = \"delivered\"\nflow = \"p\"\nthresholds = [\"p(95) > 0.9\", \"count > 1\"]",
                "metric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"rate > 0.9\", \"avg < 1\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![
                ("aggregation-not-for-samples", 0),
                ("aggregation-not-for-samples", 1),
            ],
        ),
        (
            "a window that starts at the end of the run",
            vec![assert_table(
                "metric = \"delay_s\"\nflow = \"p\"\nstart_s = 60\nthresholds = [\"max < 1\"]",
            )],
            vec![("assert-starts-after-the-end", 0)],
        ),
        (
            "a name given twice, and one taken by a default",
            [
                "name = \"same\"\nmetric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
                "name = \"same\"\nmetric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 2\"]",
                "metric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
                "name = \"gap-s-3\"\nmetric = \"gap_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
            ]
            .map(assert_table)
            .to_vec(),
            vec![("assert-name-taken", 1), ("assert-name-taken", 3)],
        ),
    ];
    let base = base();
    for (case, asserts, expected) in cases {
        let (text, lines) = with_tables(&base, &asserts);
        assert_eq!(errors_by_table(&text, &lines), expected, "{case}:\n{text}");
    }
}

#[test]
fn a_value_the_parser_refuses_is_reported_where_it_is() {
    let base = base();
    for fields in [
        "metric = \"delay_ms\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
        "metric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"p(95) 1\"]",
        "metric = \"delay_s\"\nflow = \"p\"\nthresholds = \"max < 1\"",
        "name = \"Delay\"\nmetric = \"delay_s\"\nflow = \"p\"\nthresholds = [\"max < 1\"]",
        "metric = \"delay_s\"\nflow = \"P\"\nthresholds = [\"max < 1\"]",
        "metric = \"delay_s\"\nflow = \"p\"\nsender = 0\nthresholds = [\"max < 1\"]",
        "metric = \"delay_s\"\nflow = \"p\"\nstart_s = -1\nthresholds = [\"max < 1\"]",
        "metric = \"delay_s\"\nflow = \"p\"\nduration_s = 0\nthresholds = [\"max < 1\"]",
        "metric = \"reroute_s\"\nflow = \"p\"\nevent = \"cut\"\nthresholds = [\"max < 1\"]",
        "metric = \"busy_pct\"\nband = \"mesh6\"\nthresholds = [\"max < 1\"]",
        "metric = \"busy_pct\"\nwhen = 3\nthresholds = [\"max < 1\"]",
        "flow = \"p\"\nthresholds = [\"max < 1\"]",
        "metric = \"delay_s\"\nflow = \"p\"",
        "metric = \"frames\"\ncategory = \"fragments\"\nthresholds = [\"max == 0\"]",
    ] {
        let (text, lines) = with_tables(&base, &[assert_table(fields)]);
        assert_eq!(
            errors_by_table(&text, &lines),
            [("toml", 0)],
            "{fields}:\n{text}"
        );
    }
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
    let scenario = parse(&text).expect("valid");
    let names: Vec<&str> = scenario
        .asserts()
        .iter()
        .map(|a| a.name().as_str())
        .collect();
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
        ]
    );
    let follows: Vec<Option<EventKind>> = scenario
        .asserts()
        .iter()
        .map(|a| a.metric().follows())
        .collect();
    let (cut, radar) = (Some(EventKind::LinkCut), Some(EventKind::Radar));
    assert_eq!(
        follows,
        [
            cut, None, None, cut, None, None, None, None, None, radar, None, None
        ],
        "the samples of reroute_s, route_switch_s and channel_move_s follow events"
    );
}

#[test]
fn an_assert_name_is_a_hyphenated_word_list_as_a_flows() {
    for (name, valid) in [
        ("cut-heals", true),
        ("t2", true),
        ("a", true),
        ("Cut", false),
        ("cut_heals", false),
        ("cut--heals", false),
        ("-cut", false),
        ("", false),
        (&"a".repeat(251), true),
        (&"a".repeat(252), false),
    ] {
        assert_eq!(
            AssertName::try_from(name.to_owned()).is_ok(),
            valid,
            "{name:?}"
        );
    }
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
