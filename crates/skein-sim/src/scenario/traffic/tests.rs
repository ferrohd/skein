// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of traffic in scenario texts.

use super::*;
use crate::scenario::tests::{errors_by_table, node, parse, with_tables};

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
        node(1, 0.0),
        node(2, 100.0),
        node(3, 200.0),
    )
}

fn flow(kind: &str, fields: &str) -> String {
    format!("[[traffic]]\nkind = \"{kind}\"\n{fields}\n")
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
            vec![flow("cot", "from = [1, 3]"), flow("geochat", "from = [3]")],
            vec![],
        ),
        (
            "CoT from a node without an EUD",
            vec![flow("cot", "from = [1, 2]")],
            vec![("no-eud", 0)],
        ),
        (
            "GeoChat from no one",
            vec![flow("geochat", "from = []")],
            vec![("no-nodes-listed", 0)],
        ),
        (
            "GeoChat from a node twice and one of a group",
            vec![flow("geochat", "from = [3, 3, 9]")],
            vec![("node-repeated", 0), ("not-a-node", 0)],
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
            vec![
                flow("bulk", "from = 1\nto = 3"),
                flow("tcp_tls", "from = 3\nto = 1"),
            ],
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
            vec![flow("tcp_tls", "from = 3\nto = 3")],
            vec![("flow-to-itself", 0)],
        ),
        (
            "TLS to a node of a group",
            vec![flow("tcp_tls", "from = 3\nto = 9")],
            vec![("not-a-node", 0)],
        ),
        // The internet: from an EUD, through a gateway.
        (
            "internet and TLS to the internet from EUDs",
            vec![
                flow("internet", "from = 3"),
                flow("tcp_tls", "from = 1\nto = \"internet\""),
            ],
            vec![],
        ),
        (
            "internet from a node without an EUD",
            vec![flow("internet", "from = 2")],
            vec![("no-eud", 0)],
        ),
        (
            "TLS to the internet from a node without an EUD",
            vec![flow("tcp_tls", "from = 2\nto = \"internet\"")],
            vec![("no-eud", 0)],
        ),
        (
            "TLS to a place that is neither",
            vec![flow("tcp_tls", "from = 1\nto = \"intranet\"")],
            vec![("toml", 0)],
        ),
        (
            "TLS to node 0",
            vec![flow("tcp_tls", "from = 1\nto = 0")],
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
fn internet_traffic_needs_a_gateway_in_the_scenario_or_its_settings() {
    let eud = format!("{}eud = {{ attached = true }}\n", node(1, 0.0));
    for (case, base, refused) in [
        ("no gateway", eud.clone(), true),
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
        for kind in [
            flow("internet", "from = 1"),
            flow("tcp_tls", "from = 1\nto = \"internet\""),
        ] {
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
fn every_traffic_kind_reads_into_its_flow_in_file_order() {
    let flows = [
        flow(
            "ptt",
            "talkgroup = 16\ntalkers = [3, 1]\nburst_s = 2.5\nevery_s = 20",
        ),
        flow("cot", "from = [3, 1]"),
        flow("geochat", "from = [1]"),
        flow("video_subscribe", "node = 3\nsource = 2"),
        flow("video_source", "node = 2"),
        flow("bulk", "from = 3\nto = 1"),
        flow("internet", "from = 3"),
        flow("tcp_tls", "from = 1\nto = 3"),
        flow("tcp_tls", "from = 3\nto = \"internet\""),
    ];
    let (text, _) = with_tables(&nodes(), &flows);
    let scenario = parse(&text).unwrap_or_else(|e| panic!("{e:?}"));
    let shown: Vec<String> = scenario.traffic().iter().map(ToString::to_string).collect();
    assert_eq!(
        shown,
        [
            "ptt on TG16: talkers 1, 3, 2.5 s every 20 s",
            "cot from 1, 3",
            "geochat from 1",
            "video_subscribe: node 3 watches node 2",
            "video_source on node 2",
            "bulk from node 3 to node 1",
            "internet from node 3",
            "tcp_tls from node 1 to node 3",
            "tcp_tls from node 3 to the internet",
        ]
    );
    let run = scenario.expand(None).expect("run");
    assert_eq!(run.traffic(), scenario.traffic());
}
