// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of traffic in scenario texts.

use std::collections::BTreeMap;

use skein_common::testing::{node_id, secs};
use strum::VariantArray;

use super::check::{Gateways, check_traffic, window};
use super::*;
use crate::scenario::events::check::Capabilities;
use crate::scenario::raw::traffic::{Destination, RawTraffic};
use crate::scenario::tests::{errors_by_table, parse, with_tables};
use crate::scenario::values::{DATAGRAM_HEADER_BYTES, Transport};
use crate::testing::static_node;
use crate::units::Seconds;

#[test]
fn a_talkgroup_is_1_to_16() {
    for (n, valid) in [
        (-1, false),
        (0, false),
        (1, true),
        (16, true),
        (17, false),
        (257, false),
    ] {
        assert_eq!(
            Talkgroup::try_from(n).map(Talkgroup::get).ok(),
            valid.then(|| u8::try_from(n).expect("small")),
            "talkgroup {n}"
        );
    }
}

/// Three `[[nodes]]`:
/// - 1: a gateway with an attached EUD;
/// - 2: a node without an EUD;
/// - 3: a node with a detached EUD.
fn nodes() -> String {
    format!(
        "{}eud = {{ attached = true }}\n[nodes.settings]\ngateway.uplink_enabled = true\n\
         {}{}eud = {{ attached = false }}\n",
        static_node(1, 0.0),
        static_node(2, 100.0),
        static_node(3, 200.0),
    )
}

fn flow(kind: &str, fields: &str) -> String {
    format!("[[traffic]]\nkind = \"{kind}\"\n{fields}\n")
}

/// A `cot` or `geochat` flow from `from`: 578 B every 30 s, an ATAK self-position report in XML at
/// ATAK's stationary mesh rate (ADR-121's references).
fn reports(kind: &str, from: &str) -> String {
    flow(kind, &format!("from = {from}\nevery_s = 30\nsize_b = 578"))
}

/// A `tcp_tls` flow from `from` to `to`: a session every 5 s, each answered with 16 KiB, one of
/// RFC 9411's object sizes (ADR-126's references).
fn tls(from: &str, to: &str) -> String {
    flow(
        "tcp_tls",
        &format!("from = {from}\nto = {to}\nevery_s = 5\nsize_b = 16384"),
    )
}

fn ptt(talkers: &str, burst_s: u32, every_s: u32) -> String {
    flow(
        "ptt",
        &format!("talkgroup = 1\ntalkers = {talkers}\nburst_s = {burst_s}\nevery_s = {every_s}"),
    )
}

/// A table row: case, flows, and the expected problems as (label, index of the flow).
type Case = (&'static str, Vec<String>, Vec<(&'static str, usize)>);

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one table with a row per way for a flow to be possible or not"
)]
fn every_impossible_flow_is_reported_at_its_table() {
    let cases: Vec<Case> = vec![
        // PTT: on the node, not at its EUD.
        (
            "talkers with and without an EUD",
            vec![ptt("[2, 1, 3]", 5, 30)],
            vec![],
        ),
        (
            "a talker of a group",
            vec![ptt("[1, 9]", 5, 30)],
            vec![("not-a-node", 0)],
        ),
        (
            "no talkers",
            vec![ptt("[]", 5, 30)],
            vec![("no-nodes-listed", 0)],
        ),
        (
            "a talker twice",
            vec![ptt("[1, 2, 1]", 5, 30)],
            vec![("node-repeated", 0)],
        ),
        (
            "a burst as long as its period",
            vec![ptt("[1]", 30, 30)],
            vec![("burst-not-shorter", 0)],
        ),
        (
            "a talkgroup above 16",
            vec![ptt("[1]", 5, 30).replace("talkgroup = 1", "talkgroup = 17")],
            vec![("toml", 0)],
        ),
        (
            "a burst of no time",
            vec![ptt("[1]", 0, 30)],
            vec![("toml", 0)],
        ),
        (
            "a rate before S2.10",
            vec![ptt("[1]", 5, 30) + "codec = \"opus\"\n"],
            vec![("toml", 0)],
        ),
        // CoT and GeoChat: at EUDs.
        (
            "CoT and GeoChat from EUDs, attached or not",
            vec![reports("cot", "[1, 3]"), reports("geochat", "[3]")],
            vec![],
        ),
        (
            "CoT from a node without an EUD",
            vec![reports("cot", "[1, 2]")],
            vec![("no-eud", 0)],
        ),
        (
            "GeoChat from no one",
            vec![reports("geochat", "[]")],
            vec![("no-nodes-listed", 0)],
        ),
        (
            "GeoChat from a node twice and one of a group",
            vec![reports("geochat", "[3, 3, 9]")],
            vec![("node-repeated", 0), ("not-a-node", 0)],
        ),
        (
            "CoT without its period, GeoChat without its size",
            vec![
                flow("cot", "from = [1]\nsize_b = 578"),
                flow("geochat", "from = [1]\nevery_s = 30"),
            ],
            vec![("toml", 0)],
        ),
        (
            "CoT every 0 s",
            vec![flow("cot", "from = [1]\nevery_s = 0\nsize_b = 578")],
            vec![("toml", 0)],
        ),
        (
            "GeoChat past one 1500-byte frame",
            vec![flow("geochat", "from = [1]\nevery_s = 30\nsize_b = 1473")],
            vec![("toml", 0)],
        ),
        (
            "CoT shorter than the header",
            vec![flow("cot", "from = [1]\nevery_s = 30\nsize_b = 23")],
            vec![("toml", 0)],
        ),
        (
            "CoT from a node without an EUD, twice: one problem each",
            vec![reports("cot", "[2, 2]")],
            vec![("no-eud", 0), ("node-repeated", 0)],
        ),
        (
            "PTT from a node of a group, twice",
            vec![ptt("[9, 9]", 5, 30)],
            vec![("not-a-node", 0), ("node-repeated", 0)],
        ),
        // Video.
        (
            "a subscription before its source in the file",
            vec![
                flow("video_subscribe", "node = 1\nsource = 2"),
                flow("video_source", "node = 2"),
            ],
            vec![],
        ),
        (
            "a subscription to a node without a camera",
            vec![
                flow("video_source", "node = 2"),
                flow("video_subscribe", "node = 3\nsource = 1"),
            ],
            vec![("not-a-video-source", 1)],
        ),
        (
            "a subscription at a node without an EUD",
            vec![
                flow("video_source", "node = 1"),
                flow("video_subscribe", "node = 2\nsource = 1"),
            ],
            vec![("no-eud", 1)],
        ),
        (
            "a subscription to a node of a group",
            vec![flow("video_subscribe", "node = 1\nsource = 9")],
            vec![("not-a-node", 0)],
        ),
        (
            "a subscription to the viewer's own node's camera (#312)",
            vec![
                flow("video_source", "node = 3"),
                flow("video_subscribe", "node = 3\nsource = 3"),
            ],
            vec![],
        ),
        (
            "a subscription to its own node's camera at a node without an EUD",
            vec![
                flow("video_source", "node = 2"),
                flow("video_subscribe", "node = 2\nsource = 2"),
            ],
            vec![("no-eud", 1)],
        ),
        (
            "a subscription to its own node without a camera",
            vec![flow("video_subscribe", "node = 1\nsource = 1")],
            vec![("not-a-video-source", 0)],
        ),
        (
            "two sources on one node",
            vec![
                flow("video_source", "node = 2"),
                flow("video_source", "node = 2"),
            ],
            vec![("second-video-source", 1)],
        ),
        // EUD to EUD.
        (
            "bulk and TLS between EUDs",
            vec![flow("bulk", "from = 1\nto = 3"), tls("3", "1")],
            vec![],
        ),
        (
            "bulk to a node without an EUD",
            vec![flow("bulk", "from = 1\nto = 2")],
            vec![("no-eud", 0)],
        ),
        (
            "bulk from a node without an EUD",
            vec![flow("bulk", "from = 2\nto = 1")],
            vec![("no-eud", 0)],
        ),
        (
            "TLS from an EUD to itself",
            vec![tls("3", "3")],
            vec![("flow-to-itself", 0)],
        ),
        (
            "bulk from a node without an EUD to itself: the node checked once",
            vec![flow("bulk", "from = 2\nto = 2")],
            vec![("flow-to-itself", 0), ("no-eud", 0)],
        ),
        (
            "TLS from a node of a group to itself",
            vec![tls("9", "9")],
            vec![("flow-to-itself", 0), ("not-a-node", 0)],
        ),
        (
            "TLS to a node of a group",
            vec![tls("3", "9")],
            vec![("not-a-node", 0)],
        ),
        // The internet: from an EUD, through a gateway.
        (
            "internet and TLS to the internet from EUDs",
            vec![flow("internet", "from = 3"), tls("1", "\"internet\"")],
            vec![],
        ),
        (
            "internet from a node without an EUD",
            vec![flow("internet", "from = 2")],
            vec![("no-eud", 0)],
        ),
        (
            "TLS to the internet from a node without an EUD",
            vec![tls("2", "\"internet\"")],
            vec![("no-eud", 0)],
        ),
        (
            "TLS to a place that is neither",
            vec![tls("1", "\"intranet\"")],
            vec![("toml", 0)],
        ),
        (
            "TLS without its period, TLS without its size",
            vec![
                flow("tcp_tls", "from = 1\nto = 3\nsize_b = 16384"),
                flow("tcp_tls", "from = 1\nto = 3\nevery_s = 5"),
            ],
            vec![("toml", 0)],
        ),
        (
            "TLS every 0 s",
            vec![flow("tcp_tls", "from = 1\nto = 3\nevery_s = 0\nsize_b = 1")],
            vec![("toml", 0)],
        ),
        (
            "TLS answered with nothing",
            vec![flow("tcp_tls", "from = 1\nto = 3\nevery_s = 5\nsize_b = 0")],
            vec![("toml", 0)],
        ),
        (
            "TLS answered with more than a u32 of bytes",
            vec![flow(
                "tcp_tls",
                "from = 1\nto = 3\nevery_s = 5\nsize_b = 4294967296",
            )],
            vec![("toml", 0)],
        ),
        (
            "TLS answered with one byte, and with the most",
            vec![
                flow("tcp_tls", "from = 1\nto = 3\nevery_s = 5\nsize_b = 1"),
                flow(
                    "tcp_tls",
                    "from = 3\nto = 1\nevery_s = 5\nsize_b = 4294967295",
                ),
            ],
            vec![],
        ),
        ("TLS to node 0", vec![tls("1", "0")], vec![("toml", 0)]),
        // Probe: between EUDs.
        (
            "a probe between EUDs, attached or not",
            vec![flow("probe", "from = 3\nto = 1")],
            vec![],
        ),
        (
            "a probe from a node without an EUD",
            vec![flow("probe", "from = 2\nto = 1")],
            vec![("no-eud", 0)],
        ),
        (
            "a probe to itself",
            vec![flow("probe", "from = 1\nto = 1")],
            vec![("flow-to-itself", 0)],
        ),
        (
            "a probe with a rate of its own",
            vec![flow("probe", "from = 1\nto = 3\nrate_mbps = 1")],
            vec![("toml", 0)],
        ),
        // Bulk loads.
        (
            "bulk over tcp, greedy and capped, and over udp",
            vec![
                flow("bulk", "from = 1\nto = 3\nprotocol = \"tcp\""),
                flow("bulk", "from = 1\nto = 3\nrate_mbps = 2.5"),
                flow(
                    "bulk",
                    "from = 3\nto = 1\nprotocol = \"udp\"\nrate_mbps = 2\nsize_b = 1472",
                ),
            ],
            vec![],
        ),
        (
            "bulk over udp without a rate",
            vec![flow(
                "bulk",
                "from = 1\nto = 3\nprotocol = \"udp\"\nsize_b = 1200",
            )],
            vec![("udp-without-rate", 0)],
        ),
        (
            "bulk over udp without a size",
            vec![flow(
                "bulk",
                "from = 1\nto = 3\nprotocol = \"udp\"\nrate_mbps = 1",
            )],
            vec![("udp-without-size", 0)],
        ),
        (
            "bulk over udp without either, from a node without an EUD",
            vec![flow("bulk", "from = 2\nto = 3\nprotocol = \"udp\"")],
            vec![
                ("udp-without-rate", 0),
                ("udp-without-size", 0),
                ("no-eud", 0),
            ],
        ),
        (
            "bulk over tcp with a datagram size",
            vec![flow("bulk", "from = 1\nto = 3\nsize_b = 1200")],
            vec![("size-with-tcp", 0)],
        ),
        (
            "a datagram smaller than the header",
            vec![flow(
                "bulk",
                "from = 1\nto = 3\nprotocol = \"udp\"\nrate_mbps = 1\nsize_b = 23",
            )],
            vec![("toml", 0)],
        ),
        (
            "a datagram larger than a frame",
            vec![flow(
                "bulk",
                "from = 1\nto = 3\nprotocol = \"udp\"\nrate_mbps = 1\nsize_b = 1473",
            )],
            vec![("toml", 0)],
        ),
        (
            "a rate of 0",
            vec![flow("bulk", "from = 1\nto = 3\nrate_mbps = 0")],
            vec![("toml", 0)],
        ),
        (
            "an unknown protocol",
            vec![flow("bulk", "from = 1\nto = 3\nprotocol = \"sctp\"")],
            vec![("toml", 0)],
        ),
        // Windows: every kind, within the run (60 s).
        (
            "windows of every shape",
            vec![
                flow("probe", "from = 1\nto = 3\nstart_s = 59.5"),
                reports("cot", "[1]") + "duration_s = 600\n",
                ptt("[2]", 5, 30) + "start_s = 0\nduration_s = 10\n",
            ],
            vec![],
        ),
        (
            "a flow that starts at the end of the run",
            vec![flow("internet", "from = 1\nstart_s = 60")],
            vec![("flow-starts-after-the-end", 0)],
        ),
        (
            "a flow of no time",
            vec![flow("video_source", "node = 2\nduration_s = 0")],
            vec![("toml", 0)],
        ),
        (
            "a flow that starts before the run",
            vec![flow("probe", "from = 1\nto = 3\nstart_s = -1")],
            vec![("toml", 0)],
        ),
        // Names: given or `<kind>-<n>`, unique.
        (
            "names given and by default",
            vec![
                flow("probe", "from = 1\nto = 3\nname = \"reroute\""),
                flow("probe", "from = 3\nto = 1"),
            ],
            vec![],
        ),
        (
            "a name given twice",
            vec![
                flow("probe", "from = 1\nto = 3\nname = \"p\""),
                flow("bulk", "from = 3\nto = 1\nname = \"p\""),
            ],
            vec![("flow-name-taken", 1)],
        ),
        (
            "a given name that a later flow has by default",
            vec![
                flow("bulk", "from = 1\nto = 3\nname = \"bulk-2\""),
                flow("bulk", "from = 3\nto = 1"),
            ],
            vec![("flow-name-taken", 1)],
        ),
        (
            "a name that is not a hyphenated word list",
            vec![flow("probe", "from = 1\nto = 3\nname = \"probe_1\"")],
            vec![("toml", 0)],
        ),
        (
            "a name too long for its file",
            vec![flow(
                "probe",
                &format!("from = 1\nto = 3\nname = \"{}\"", "a".repeat(252)),
            )],
            vec![("toml", 0)],
        ),
        // The parser.
        (
            "an unknown kind",
            vec![flow("voip", "from = 1")],
            vec![("toml", 0)],
        ),
        (
            "a key of another kind",
            vec![flow("internet", "from = 1\nto = 3")],
            vec![("toml", 0)],
        ),
    ];
    let base = nodes();
    for (case, flows, expected) in cases {
        let (text, lines) = with_tables(&base, &flows);
        assert_eq!(errors_by_table(&text, &lines), expected, "{case}:\n{text}");
    }
}

#[test]
fn only_a_subscription_may_name_one_node_at_both_ends() {
    for &kind in TrafficKind::VARIANTS {
        // Node 3, with an EUD and a camera, at both ends (#312).
        let (fields, expected) = match kind {
            TrafficKind::VideoSubscribe => ("node = 3\nsource = 3", vec![]),
            TrafficKind::Bulk | TrafficKind::Probe => {
                ("from = 3\nto = 3", vec![("flow-to-itself", 1)])
            }
            TrafficKind::TcpTls => (
                "from = 3\nto = 3\nevery_s = 5\nsize_b = 16384",
                vec![("flow-to-itself", 1)],
            ),
            // One node, or a list, which names each node once.
            TrafficKind::Ptt
            | TrafficKind::Cot
            | TrafficKind::Geochat
            | TrafficKind::VideoSource
            | TrafficKind::Internet => continue,
        };
        let flows = [
            flow("video_source", "node = 3"),
            flow(&kind.to_string(), fields),
        ];
        let (text, lines) = with_tables(&nodes(), &flows);
        assert_eq!(errors_by_table(&text, &lines), expected, "{kind}:\n{text}");
    }
}

#[test]
fn internet_traffic_needs_a_gateway_in_the_scenario_or_its_settings() {
    let eud = format!("{}eud = {{ attached = true }}\n", static_node(1, 0.0));
    let group = |count: &str| {
        format!(
            "node_count = 3\n{eud}[[groups]]\ncount = {count}\n\
             placement = {{ kind = \"chain\", start = [0.0, 0.0], spacing_m = 1.0, height_m = 1.0 }}\n\
             [groups.settings]\ngateway.uplink_enabled = true\n"
        )
    };
    for (case, base, refused) in [
        ("no gateway", eud.clone(), true),
        (
            "a gateway group of a fixed count: in every run",
            group("2"),
            false,
        ),
        (
            "a gateway group of the rest: not in every run",
            group("\"rest\""),
            true,
        ),
        (
            "a gateway by the scenario's settings",
            format!("[settings]\ngateway.uplink_enabled = true\n{eud}"),
            false,
        ),
        (
            "the scenario's gateway switched off by the node's settings",
            format!(
                "[settings]\ngateway.uplink_enabled = true\n{eud}\
                 [nodes.settings]\ngateway.uplink_enabled = false\n"
            ),
            true,
        ),
    ] {
        for kind in [flow("internet", "from = 1"), tls("1", "\"internet\"")] {
            let (text, lines) = with_tables(&base, &[kind]);
            let expected = if refused {
                vec![("no-gateway", 0)]
            } else {
                vec![]
            };
            assert_eq!(errors_by_table(&text, &lines), expected, "{case}:\n{text}");
        }
    }
}

#[test]
fn a_session_goes_to_a_node_or_the_internet_and_an_error_names_both() {
    #[derive(serde::Deserialize)]
    struct Table {
        to: Destination,
    }
    let expecting = "expected a node ID, or \"internet\"";
    for (value, expected) in [
        ("4", Ok(Destination::Node(node_id(4)))),
        ("\"internet\"", Ok(Destination::Internet)),
        ("0", Err(format!("invalid value: integer `0`, {expecting}"))),
        (
            "255",
            Err(format!("invalid value: integer `255`, {expecting}")),
        ),
        (
            "\"intranet\"",
            Err(format!("invalid value: string \"intranet\", {expecting}")),
        ),
        (
            "true",
            Err(format!("invalid type: boolean `true`, {expecting}")),
        ),
    ] {
        let read = toml::from_str::<Table>(&format!("to = {value}"))
            .map(|table| table.to)
            .map_err(|e| e.message().to_owned());
        assert_eq!(read, expected, "to = {value}");
    }
}

/// Position of each variant in `VARIANTS`; the exhaustive match stops compiling when one is added.
fn traffic_kind_index(kind: TrafficKind) -> usize {
    match kind {
        TrafficKind::Ptt => 0,
        TrafficKind::Cot => 1,
        TrafficKind::Geochat => 2,
        TrafficKind::VideoSource => 3,
        TrafficKind::VideoSubscribe => 4,
        TrafficKind::Bulk => 5,
        TrafficKind::Internet => 6,
        TrafficKind::TcpTls => 7,
        TrafficKind::Probe => 8,
    }
}

#[test]
fn every_traffic_kind_is_read_by_its_name_and_printed_with_it() {
    for (i, &kind) in TrafficKind::VARIANTS.iter().enumerate() {
        assert_eq!(traffic_kind_index(kind), i, "TrafficKind::VARIANTS order");
    }
    skein_common::name::assert_text_forms::<TrafficKind>(&[
        "ptt",
        "cot",
        "geochat",
        "video_source",
        "video_subscribe",
        "bulk",
        "internet",
        "tcp_tls",
        "probe",
    ]);
    // The parser's names (serde) are the same: each kind's minimal table reads into its kind.
    let nodes: BTreeMap<NodeId, Capabilities> = [1, 2]
        .into_iter()
        .map(|n| {
            let capabilities = Capabilities {
                uplink: None,
                mounting: None,
                eud: Some(crate::scenario::EudLink::Attached),
            };
            (node_id(n), capabilities)
        })
        .collect();
    let raw = |kind: TrafficKind, fields: &str| -> RawTraffic {
        toml::from_str(&format!("kind = \"{kind}\"\n{fields}\n"))
            .unwrap_or_else(|e| panic!("{kind}: {e}"))
    };
    for &kind in TrafficKind::VARIANTS {
        let fields = match kind {
            TrafficKind::Ptt => "talkgroup = 1\ntalkers = [1]\nburst_s = 1\nevery_s = 2",
            TrafficKind::Cot | TrafficKind::Geochat => "from = [1]\nevery_s = 30\nsize_b = 578",
            TrafficKind::VideoSource => "node = 1",
            TrafficKind::VideoSubscribe => "node = 1\nsource = 2",
            TrafficKind::Bulk | TrafficKind::Probe => "from = 1\nto = 2",
            TrafficKind::TcpTls => "from = 1\nto = 2\nevery_s = 5\nsize_b = 16384",
            TrafficKind::Internet => "from = 1",
        };
        // After node 2's video source, which a subscription needs: only checked flows are made.
        let source = raw(TrafficKind::VideoSource, "node = 2");
        let flows = check_traffic(
            vec![((), source), ((), raw(kind, fields))],
            &nodes,
            Gateways::InEveryRun,
            Duration::from_secs(60),
        )
        .unwrap_or_else(|problems| panic!("{kind}: {problems:?}"));
        assert_eq!(flows.last().map(|f| f.traffic().kind()), Some(kind));
    }
}

#[test]
fn flows_with_a_problem_are_never_made_and_each_problem_comes_with_its_flow() {
    let eud = Capabilities {
        uplink: None,
        mounting: None,
        eud: Some(crate::scenario::EudLink::Attached),
    };
    let nodes = BTreeMap::from([(node_id(1), eud)]);
    let raw = |text: &str| -> RawTraffic { toml::from_str(text).expect("a flow") };
    let flows = vec![
        (
            "fine",
            raw("kind = \"cot\"\nfrom = [1]\nevery_s = 30\nsize_b = 578\n"),
        ),
        (
            "no source",
            raw("kind = \"video_subscribe\"\nnode = 1\nsource = 1\n"),
        ),
        ("stranger", raw("kind = \"bulk\"\nfrom = 1\nto = 9\n")),
    ];
    let Err(problems) = check_traffic(flows, &nodes, Gateways::InEveryRun, Duration::from_secs(60))
    else {
        panic!("flows with two problems");
    };
    let labels: Vec<(&str, &str)> = problems.iter().map(|(i, p)| (*i, p.kind())).collect();
    // The subscriptions' sources last: a source may come after its subscribers.
    assert_eq!(
        labels,
        [
            ("stranger", "not-a-node"),
            ("no source", "not-a-video-source")
        ]
    );
}

#[test]
fn a_ptt_burst_is_shorter_than_its_period_and_a_directed_flow_joins_two_nodes() {
    let seconds = |s: f64| PositiveSeconds::try_from(s).expect("above 0");
    let timing = PttTiming::new(seconds(2.5), seconds(20.0)).expect("shorter");
    assert_eq!(
        (timing.burst(), timing.every()),
        (Duration::from_millis(2500), Duration::from_secs(20))
    );
    assert_eq!(PttTiming::new(seconds(20.0), seconds(20.0)), None);
    assert_eq!(PttTiming::new(seconds(30.0), seconds(20.0)), None);
    let (a, b) = (node_id(1), node_id(2));
    let directed = Directed::new(a, b).expect("two nodes");
    assert_eq!((directed.sender(), directed.receiver()), (a, b));
    assert_eq!(Directed::new(a, a), None);
}

#[test]
fn every_traffic_kind_reads_into_its_flow_in_file_order() {
    let flows = [
        flow(
            "ptt",
            "talkgroup = 16\ntalkers = [3, 1]\nburst_s = 2.5\nevery_s = 20",
        ),
        reports("cot", "[3, 1]"),
        reports("geochat", "[1]"),
        flow("video_subscribe", "node = 3\nsource = 2"),
        flow("video_source", "node = 2"),
        flow("bulk", "from = 3\nto = 1"),
        flow("internet", "from = 3"),
        tls("1", "3"),
        tls("3", "\"internet\""),
        flow(
            "probe",
            "from = 1\nto = 3\nname = \"reroute\"\nstart_s = 20",
        ),
        flow("bulk", "from = 1\nto = 3\nrate_mbps = 2\nduration_s = 30"),
        flow(
            "bulk",
            "from = 3\nto = 1\nprotocol = \"udp\"\nrate_mbps = 0.5\nsize_b = 1200\n\
             start_s = 10\nduration_s = 5",
        ),
    ];
    let (text, _) = with_tables(&nodes(), &flows);
    let scenario = parse(&text).unwrap_or_else(|e| panic!("{e:?}"));
    let shown: Vec<String> = scenario.traffic().iter().map(ToString::to_string).collect();
    assert_eq!(
        shown,
        [
            "ptt-1: ptt on TG16: talkers 3, 1, 2.5 s every 20 s",
            "cot-2: cot from 3, 1, 578 B every 30 s",
            "geochat-3: geochat from 1, 578 B every 30 s",
            "video-subscribe-4: video_subscribe: node 3 watches node 2",
            "video-source-5: video_source on node 2",
            "bulk-6: bulk from node 3 to node 1, tcp",
            "internet-7: internet from node 3",
            "tcp-tls-8: tcp_tls from node 1 to node 3, a session every 5 s, each answered with \
             16384 B",
            "tcp-tls-9: tcp_tls from node 3 to the internet, a session every 5 s, each answered \
             with 16384 B",
            "reroute: probe from node 1 to node 3, 64 B every 20 ms, from 20 s",
            "bulk-11: bulk from node 1 to node 3, tcp at most 2 Mb/s, for 30 s",
            "bulk-12: bulk from node 3 to node 1, udp 0.5 Mb/s in datagrams of 1200 B, \
             from 10 s for 5 s",
        ]
    );
    let run = scenario.default_run();
    assert_eq!(run.traffic(), scenario.traffic());
}

#[test]
fn a_flow_ends_after_its_length_or_with_the_run() {
    let run = Duration::from_secs(60);
    let seconds = |s: f64| PositiveSeconds::try_from(s).expect("above 0");
    for (start, length, end) in [
        (0, FlowLength::UntilTheEnd, 60.0),
        (20, FlowLength::UntilTheEnd, 60.0),
        (20, FlowLength::For(seconds(5.5)), 25.5),
        (20, FlowLength::For(seconds(40.0)), 60.0),
        (20, FlowLength::For(seconds(1e9)), 60.0),
    ] {
        let window = FlowWindow::new(Duration::from_secs(start), length);
        assert_eq!(
            window.end(run).as_secs_f64(),
            end,
            "from {start} s, {length:?}"
        );
    }
}

#[test]
fn a_window_starts_before_the_end_of_the_run() {
    let run = Duration::from_secs(60);
    let at = |s: f64| Some(Seconds::try_from(s).expect("a time"));
    let five = PositiveSeconds::try_from(5.0).expect("above 0");
    for ((start_s, duration_s), expected) in [
        (
            (None, None),
            Ok(FlowWindow::new(Duration::ZERO, FlowLength::UntilTheEnd)),
        ),
        (
            (at(59.5), Some(five)),
            Ok(FlowWindow::new(secs(59.5), FlowLength::For(five))),
        ),
        (
            (at(60.0), None),
            Err("starts at 60 s, not before the end of the run (60 s)"),
        ),
        (
            (at(1e9), Some(five)),
            Err("starts at 1000000000 s, not before the end of the run (60 s)"),
        ),
    ] {
        assert_eq!(
            window(start_s, duration_s, run).map_err(|late| late.to_string()),
            expected.map_err(str::to_owned),
            "from {start_s:?} for {duration_s:?}"
        );
    }
}

#[test]
fn a_datagram_carries_the_header_and_fits_one_frame() {
    for (n, valid) in [
        (-1, false),
        (23, false),
        (24, true),
        (64, true),
        (1472, true),
        (1473, false),
        (70_000, false),
    ] {
        assert_eq!(
            DatagramSize::try_from(n).map(DatagramSize::get).ok(),
            valid.then(|| u16::try_from(n).expect("small")),
            "{n} B"
        );
    }
    assert!(
        PROBE_SIZE.get() >= DATAGRAM_HEADER_BYTES,
        "a probe holds the header"
    );
}

#[test]
fn a_flow_name_is_a_hyphenated_word_list_that_fits_a_file_name() {
    for (name, valid) in [
        ("reroute", true),
        ("probe-1", true),
        ("a1-b2-c3", true),
        (&*"a".repeat(251), true),
        (&*"a".repeat(252), false),
        ("", false),
        ("Probe", false),
        ("probe_1", false),
        ("probe--1", false),
        ("-probe", false),
        ("probe.csv", false),
        ("a/b", false),
    ] {
        assert_eq!(
            FlowName::try_from(name.to_owned()).is_ok(),
            valid,
            "{name:?}"
        );
    }
    // Every kind's default name is a name.
    for &kind in TrafficKind::VARIANTS {
        let name = FlowName::default_for(kind, 253);
        assert!(
            FlowName::try_from(name.as_str().to_owned()).is_ok(),
            "{name}"
        );
    }
}

#[test]
fn the_longest_flow_names_file_is_a_whole_path_component() {
    let longest = FlowName::try_from("a".repeat(251)).expect("the longest name");
    let file = longest.file_name();
    assert_eq!(file, format!("{}.csv", "a".repeat(251)));
    assert_eq!(file.len(), 255, "NAME_MAX");
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::File::create_new(dir.path().join(&file)).expect("a file of the longest name");
}

#[test]
fn every_protocol_is_read_by_its_name_and_printed_with_it() {
    skein_common::name::assert_text_forms::<Transport>(&["tcp", "udp"]);
}
