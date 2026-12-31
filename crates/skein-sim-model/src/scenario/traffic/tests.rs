// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of traffic in scenario texts.

use std::collections::BTreeMap;

use rstest::rstest;
use skein_common::testing::{node_id, secs};
use strum::VariantArray;

use super::check::{Gateways, check_traffic, window};
use super::*;
use crate::scenario::events::check::Capabilities;
use crate::scenario::raw::traffic::{Destination, RawTraffic};
use crate::scenario::targets::{GroupName, Member, NodeRef};
use crate::scenario::tests::{errors_by_table, parse, with_tables};
use crate::scenario::values::{DATAGRAM_HEADER_BYTES, Transport};
use crate::testing::static_node;
use crate::units::Seconds;

#[rstest]
#[case::negative(-1, false)]
#[case::zero(0, false)]
#[case::the_first(1, true)]
#[case::the_last(16, true)]
#[case::just_above(17, false)]
#[case::beyond_a_byte(257, false)]
fn a_talkgroup_is_1_to_16(#[case] n: i64, #[case] valid: bool) {
    assert_eq!(
        Talkgroup::try_from(n).map(Talkgroup::get).ok(),
        valid.then(|| u8::try_from(n).expect("small"))
    );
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

/// A `cot`, `geochat` or `broadcast` flow from `from`: 578 B every 30 s, an ATAK self-position
/// report in XML at ATAK's stationary mesh rate (ADR-121's references).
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

#[rstest]
// PTT: on the node, not at its EUD.
#[case::talkers_with_and_without_an_eud(vec![ptt("[2, 1, 3]", 5, 30)], vec![])]
#[case::a_talker_of_a_group(vec![ptt("[1, 9]", 5, 30)], vec![("not-a-node", 0)])]
#[case::no_talkers(vec![ptt("[]", 5, 30)], vec![("no-nodes-listed", 0)])]
#[case::a_talker_twice(vec![ptt("[1, 2, 1]", 5, 30)], vec![("node-repeated", 0)])]
#[case::a_burst_as_long_as_its_period(vec![ptt("[1]", 30, 30)], vec![("burst-not-shorter", 0)])]
#[case::a_talker_twice_and_a_burst_as_long_as_its_period(
    vec![ptt("[1, 1]", 30, 30)], vec![("node-repeated", 0), ("burst-not-shorter", 0)]
)]
#[case::a_talkgroup_above_16(
    vec![ptt("[1]", 5, 30).replace("talkgroup = 1", "talkgroup = 17")], vec![("toml", 0)]
)]
#[case::a_burst_of_no_time(vec![ptt("[1]", 0, 30)], vec![("toml", 0)])]
#[case::a_rate_before_s2_10(vec![ptt("[1]", 5, 30) + "codec = \"opus\"\n"], vec![("toml", 0)])]
// CoT and GeoChat: at EUDs.
#[case::cot_and_geochat_from_euds_attached_or_not(
    vec![reports("cot", "[1, 3]"), reports("geochat", "[3]")], vec![]
)]
#[case::cot_from_a_node_without_an_eud(vec![reports("cot", "[1, 2]")], vec![("no-eud", 0)])]
#[case::geochat_from_no_one(vec![reports("geochat", "[]")], vec![("no-nodes-listed", 0)])]
#[case::geochat_from_a_node_twice_and_one_of_a_group(
    vec![reports("geochat", "[3, 3, 9]")], vec![("node-repeated", 0), ("not-a-node", 0)]
)]
#[case::cot_without_its_period_geochat_without_its_size(
    vec![
        flow("cot", "from = [1]\nsize_b = 578"),
        flow("geochat", "from = [1]\nevery_s = 30"),
    ],
    vec![("toml", 0)]
)]
#[case::cot_every_0_s(
    vec![flow("cot", "from = [1]\nevery_s = 0\nsize_b = 578")], vec![("toml", 0)]
)]
#[case::geochat_past_one_1500_byte_frame(
    vec![flow("geochat", "from = [1]\nevery_s = 30\nsize_b = 1473")], vec![("toml", 0)]
)]
#[case::cot_shorter_than_the_header(
    vec![flow("cot", "from = [1]\nevery_s = 30\nsize_b = 23")], vec![("toml", 0)]
)]
#[case::cot_from_a_node_without_an_eud_twice_one_problem_each(
    vec![reports("cot", "[2, 2]")], vec![("no-eud", 0), ("node-repeated", 0)]
)]
#[case::ptt_from_a_node_of_a_group_twice(
    vec![ptt("[9, 9]", 5, 30)], vec![("not-a-node", 0), ("node-repeated", 0)]
)]
// Broadcasts: at EUDs, as CoT and GeoChat (ADR-140).
#[case::broadcasts_from_euds_attached_or_not(vec![reports("broadcast", "[1, 3]")], vec![])]
#[case::broadcasts_from_a_node_without_an_eud(
    vec![reports("broadcast", "[1, 2]")], vec![("no-eud", 0)]
)]
#[case::broadcasts_from_no_one(vec![reports("broadcast", "[]")], vec![("no-nodes-listed", 0)])]
#[case::broadcasts_from_a_node_twice_and_one_of_a_group(
    vec![reports("broadcast", "[3, 3, 9]")], vec![("node-repeated", 0), ("not-a-node", 0)]
)]
#[case::broadcasts_without_their_period(
    vec![flow("broadcast", "from = [1]\nsize_b = 578")], vec![("toml", 0)]
)]
#[case::broadcasts_past_one_1500_byte_frame(
    vec![flow("broadcast", "from = [1]\nevery_s = 30\nsize_b = 1473")], vec![("toml", 0)]
)]
#[case::broadcasts_shorter_than_the_header(
    vec![flow("broadcast", "from = [1]\nevery_s = 30\nsize_b = 23")], vec![("toml", 0)]
)]
// Video.
#[case::a_subscription_before_its_source_in_the_file(
    vec![
        flow("video_subscribe", "node = 1\nsource = 2"),
        flow("video_source", "node = 2"),
    ],
    vec![]
)]
#[case::a_subscription_to_a_node_without_a_camera(
    vec![
        flow("video_source", "node = 2"),
        flow("video_subscribe", "node = 3\nsource = 1"),
    ],
    vec![("not-a-video-source", 1)]
)]
#[case::a_subscription_at_a_node_without_an_eud(
    vec![
        flow("video_source", "node = 1"),
        flow("video_subscribe", "node = 2\nsource = 1"),
    ],
    vec![("no-eud", 1)]
)]
#[case::a_subscription_to_a_node_of_a_group(
    vec![flow("video_subscribe", "node = 1\nsource = 9")], vec![("not-a-node", 0)]
)]
#[case::a_subscription_at_a_node_without_an_eud_to_a_node_of_a_group(
    vec![flow("video_subscribe", "node = 2\nsource = 9")],
    vec![("no-eud", 0), ("not-a-node", 0)]
)]
// #312
#[case::a_subscription_to_the_viewers_own_nodes_camera(
    vec![
        flow("video_source", "node = 3"),
        flow("video_subscribe", "node = 3\nsource = 3"),
    ],
    vec![]
)]
#[case::a_subscription_to_its_own_nodes_camera_at_a_node_without_an_eud(
    vec![
        flow("video_source", "node = 2"),
        flow("video_subscribe", "node = 2\nsource = 2"),
    ],
    vec![("no-eud", 1)]
)]
#[case::a_subscription_to_its_own_node_without_a_camera(
    vec![flow("video_subscribe", "node = 1\nsource = 1")], vec![("not-a-video-source", 0)]
)]
#[case::two_sources_on_one_node(
    vec![
        flow("video_source", "node = 2"),
        flow("video_source", "node = 2"),
    ],
    vec![("second-video-source", 1)]
)]
#[case::two_sources_on_a_node_of_a_group(
    vec![
        flow("video_source", "node = 9"),
        flow("video_source", "node = 9"),
    ],
    vec![("not-a-node", 0), ("not-a-node", 1), ("second-video-source", 1)]
)]
// EUD to EUD.
#[case::bulk_and_tls_between_euds(vec![flow("bulk", "from = 1\nto = 3"), tls("3", "1")], vec![])]
#[case::bulk_to_a_node_without_an_eud(vec![flow("bulk", "from = 1\nto = 2")], vec![("no-eud", 0)])]
#[case::bulk_from_a_node_without_an_eud(
    vec![flow("bulk", "from = 2\nto = 1")], vec![("no-eud", 0)]
)]
#[case::tls_from_an_eud_to_itself(vec![tls("3", "3")], vec![("flow-to-itself", 0)])]
#[case::bulk_from_a_node_without_an_eud_to_itself_the_node_checked_once(
    vec![flow("bulk", "from = 2\nto = 2")], vec![("flow-to-itself", 0), ("no-eud", 0)]
)]
#[case::tls_from_a_node_of_a_group_to_itself(
    vec![tls("9", "9")], vec![("flow-to-itself", 0), ("not-a-node", 0)]
)]
#[case::tls_to_a_node_of_a_group(vec![tls("3", "9")], vec![("not-a-node", 0)])]
// The internet: from an EUD, through a gateway.
#[case::internet_and_tls_to_the_internet_from_euds(
    vec![flow("internet", "from = 3"), tls("1", "\"internet\"")], vec![]
)]
#[case::internet_from_a_node_without_an_eud(
    vec![flow("internet", "from = 2")], vec![("no-eud", 0)]
)]
#[case::tls_to_the_internet_from_a_node_without_an_eud(
    vec![tls("2", "\"internet\"")], vec![("no-eud", 0)]
)]
#[case::tls_to_a_place_that_is_neither(vec![tls("1", "\"intranet\"")], vec![("toml", 0)])]
#[case::tls_without_its_period_tls_without_its_size(
    vec![
        flow("tcp_tls", "from = 1\nto = 3\nsize_b = 16384"),
        flow("tcp_tls", "from = 1\nto = 3\nevery_s = 5"),
    ],
    vec![("toml", 0)]
)]
#[case::tls_every_0_s(
    vec![flow("tcp_tls", "from = 1\nto = 3\nevery_s = 0\nsize_b = 1")], vec![("toml", 0)]
)]
#[case::tls_answered_with_nothing(
    vec![flow("tcp_tls", "from = 1\nto = 3\nevery_s = 5\nsize_b = 0")], vec![("toml", 0)]
)]
#[case::tls_answered_with_more_than_a_u32_of_bytes(
    vec![flow("tcp_tls", "from = 1\nto = 3\nevery_s = 5\nsize_b = 4294967296")], vec![("toml", 0)]
)]
#[case::tls_answered_with_one_byte_and_with_the_most(
    vec![
        flow("tcp_tls", "from = 1\nto = 3\nevery_s = 5\nsize_b = 1"),
        flow("tcp_tls", "from = 3\nto = 1\nevery_s = 5\nsize_b = 4294967295"),
    ],
    vec![]
)]
#[case::tls_to_node_0(vec![tls("1", "0")], vec![("toml", 0)])]
// Probe: between EUDs.
#[case::a_probe_between_euds_attached_or_not(vec![flow("probe", "from = 3\nto = 1")], vec![])]
#[case::a_probe_from_a_node_without_an_eud(
    vec![flow("probe", "from = 2\nto = 1")], vec![("no-eud", 0)]
)]
#[case::a_probe_to_itself(vec![flow("probe", "from = 1\nto = 1")], vec![("flow-to-itself", 0)])]
#[case::a_probe_with_a_rate_of_its_own(
    vec![flow("probe", "from = 1\nto = 3\nrate_mbps = 1")], vec![("toml", 0)]
)]
// Bulk loads.
#[case::bulk_over_tcp_greedy_and_capped_and_over_udp(
    vec![
        flow("bulk", "from = 1\nto = 3\nprotocol = \"tcp\""),
        flow("bulk", "from = 1\nto = 3\nrate_mbps = 2.5"),
        flow("bulk", "from = 3\nto = 1\nprotocol = \"udp\"\nrate_mbps = 2\nsize_b = 1472"),
    ],
    vec![]
)]
#[case::bulk_over_udp_without_a_rate(
    vec![flow("bulk", "from = 1\nto = 3\nprotocol = \"udp\"\nsize_b = 1200")],
    vec![("udp-without-rate", 0)]
)]
#[case::bulk_over_udp_without_a_size(
    vec![flow("bulk", "from = 1\nto = 3\nprotocol = \"udp\"\nrate_mbps = 1")],
    vec![("udp-without-size", 0)]
)]
#[case::bulk_over_udp_without_either_from_a_node_without_an_eud(
    vec![flow("bulk", "from = 2\nto = 3\nprotocol = \"udp\"")],
    vec![
        ("udp-without-rate", 0),
        ("udp-without-size", 0),
        ("no-eud", 0),
    ]
)]
#[case::bulk_over_tcp_with_a_datagram_size(
    vec![flow("bulk", "from = 1\nto = 3\nsize_b = 1200")], vec![("size-with-tcp", 0)]
)]
#[case::a_datagram_smaller_than_the_header(
    vec![flow("bulk", "from = 1\nto = 3\nprotocol = \"udp\"\nrate_mbps = 1\nsize_b = 23")],
    vec![("toml", 0)]
)]
#[case::a_datagram_larger_than_a_frame(
    vec![flow("bulk", "from = 1\nto = 3\nprotocol = \"udp\"\nrate_mbps = 1\nsize_b = 1473")],
    vec![("toml", 0)]
)]
#[case::a_rate_of_0(vec![flow("bulk", "from = 1\nto = 3\nrate_mbps = 0")], vec![("toml", 0)])]
#[case::an_unknown_protocol(
    vec![flow("bulk", "from = 1\nto = 3\nprotocol = \"sctp\"")], vec![("toml", 0)]
)]
// Windows: every kind, within the run (60 s).
#[case::windows_of_every_shape(
    vec![
        flow("probe", "from = 1\nto = 3\nstart_s = 59.5"),
        reports("cot", "[1]") + "duration_s = 600\n",
        ptt("[2]", 5, 30) + "start_s = 0\nduration_s = 10\n",
    ],
    vec![]
)]
#[case::a_flow_that_starts_at_the_end_of_the_run(
    vec![flow("internet", "from = 1\nstart_s = 60")], vec![("flow-starts-after-the-end", 0)]
)]
// A flow's problems in order: its window's, its own, its name's.
#[case::a_late_flow_to_a_node_of_a_group_with_a_taken_name(
    vec![
        flow("probe", "from = 1\nto = 3\nname = \"p\""),
        flow("probe", "from = 1\nto = 9\nname = \"p\"\nstart_s = 60"),
    ],
    vec![
        ("flow-starts-after-the-end", 1),
        ("not-a-node", 1),
        ("flow-name-taken", 1),
    ]
)]
#[case::a_flow_of_no_time(
    vec![flow("video_source", "node = 2\nduration_s = 0")], vec![("toml", 0)]
)]
#[case::a_flow_that_starts_before_the_run(
    vec![flow("probe", "from = 1\nto = 3\nstart_s = -1")], vec![("toml", 0)]
)]
// Names: given or `<kind>-<n>`, unique.
#[case::names_given_and_by_default(
    vec![
        flow("probe", "from = 1\nto = 3\nname = \"reroute\""),
        flow("probe", "from = 3\nto = 1"),
    ],
    vec![]
)]
#[case::a_name_given_twice(
    vec![
        flow("probe", "from = 1\nto = 3\nname = \"p\""),
        flow("bulk", "from = 3\nto = 1\nname = \"p\""),
    ],
    vec![("flow-name-taken", 1)]
)]
#[case::a_given_name_that_a_later_flow_has_by_default(
    vec![
        flow("bulk", "from = 1\nto = 3\nname = \"bulk-2\""),
        flow("bulk", "from = 3\nto = 1"),
    ],
    vec![("flow-name-taken", 1)]
)]
#[case::a_name_that_is_not_a_hyphenated_word_list(
    vec![flow("probe", "from = 1\nto = 3\nname = \"probe_1\"")], vec![("toml", 0)]
)]
#[case::a_name_too_long_for_its_file(
    vec![flow("probe", &format!("from = 1\nto = 3\nname = \"{}\"", "a".repeat(252)))],
    vec![("toml", 0)]
)]
// The parser.
#[case::an_unknown_kind(vec![flow("voip", "from = 1")], vec![("toml", 0)])]
#[case::a_key_of_another_kind(vec![flow("internet", "from = 1\nto = 3")], vec![("toml", 0)])]
fn every_impossible_flow_is_reported_at_its_table(
    #[case] flows: Vec<String>,
    #[case] expected: Vec<(&str, usize)>,
) {
    let (text, lines) = with_tables(&nodes(), &flows);
    assert_eq!(errors_by_table(&text, &lines), expected, "{text}");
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
            | TrafficKind::Broadcast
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

/// Node 1 with an attached EUD.
fn eud_node() -> String {
    format!("{}eud = {{ attached = true }}\n", static_node(1, 0.0))
}

/// A run of 3: [`eud_node`] and a group of gateways of `count`.
fn gateway_group(count: &str) -> String {
    format!(
        "node_count = 3\n{eud}[[groups]]\ncount = {count}\n\
         placement = {{ kind = \"chain\", start = [0.0, 0.0], spacing_m = 1.0, height_m = 1.0 }}\n\
         [groups.settings]\ngateway.uplink_enabled = true\n",
        eud = eud_node()
    )
}

#[rstest]
#[case::no_gateway(eud_node(), true)]
#[case::a_gateway_group_of_a_fixed_count_in_every_run(gateway_group("2"), false)]
#[case::a_gateway_group_of_the_rest_not_in_every_run(gateway_group("\"rest\""), true)]
#[case::a_gateway_by_the_scenarios_settings(
    format!("[settings]\ngateway.uplink_enabled = true\n{eud}", eud = eud_node()),
    false
)]
#[case::the_scenarios_gateway_switched_off_by_the_nodes_settings(
    format!(
        "[settings]\ngateway.uplink_enabled = true\n{eud}\
         [nodes.settings]\ngateway.uplink_enabled = false\n",
        eud = eud_node()
    ),
    true
)]
fn internet_traffic_needs_a_gateway_in_the_scenario_or_its_settings(
    #[case] base: String,
    #[case] refused: bool,
    #[values(flow("internet", "from = 1"), tls("1", "\"internet\""))] kind: String,
) {
    let (text, lines) = with_tables(&base, &[kind]);
    let expected = if refused {
        vec![("no-gateway", 0)]
    } else {
        vec![]
    };
    assert_eq!(errors_by_table(&text, &lines), expected, "{text}");
}

/// What a session's destination's error says it expects.
const EXPECTING_A_DESTINATION: &str = "expected a node ID, or \"internet\"";

#[rstest]
#[case::a_node("4", Ok(Destination::Node(node_id(4))))]
#[case::the_internet("\"internet\"", Ok(Destination::Internet))]
#[case::node_0("0", Err(format!("invalid value: integer `0`, {EXPECTING_A_DESTINATION}")))]
#[case::node_255(
    "255",
    Err(format!("invalid value: integer `255`, {EXPECTING_A_DESTINATION}"))
)]
#[case::another_place(
    "\"intranet\"",
    Err(format!("invalid value: string \"intranet\", {EXPECTING_A_DESTINATION}"))
)]
#[case::a_switch(
    "true",
    Err(format!("invalid type: boolean `true`, {EXPECTING_A_DESTINATION}"))
)]
fn a_session_goes_to_a_node_or_the_internet_and_an_error_names_both(
    #[case] value: &str,
    #[case] expected: Result<Destination, String>,
) {
    #[derive(serde::Deserialize)]
    struct Table {
        to: Destination,
    }
    let read = toml::from_str::<Table>(&format!("to = {value}"))
        .map(|table| table.to)
        .map_err(|e| e.message().to_owned());
    assert_eq!(read, expected);
}

/// What a session's destination takes as a scenario writes it (ADR-195), as errors name it.
const EXPECTING_A_TARGET: &str = "expected a node ID, a group's member as { group, member } or \
                                  { group, drawn }, or \"internet\"";

#[rstest]
#[case::a_node("4", Ok(Destination::Node(NodeRef::Node(node_id(4)))))]
#[case::a_member(
    "{ group = \"chain\", member = \"last\" }",
    Ok(Destination::Node(NodeRef::Member {
        group: GroupName::try_from("chain".to_owned()).expect("a name"),
        member: Member::Last,
    }))
)]
#[case::the_internet("\"internet\"", Ok(Destination::Internet))]
#[case::node_0("0", Err(format!("invalid value: integer `0`, {EXPECTING_A_TARGET}")))]
#[case::another_place(
    "\"intranet\"",
    Err(format!("invalid value: string \"intranet\", {EXPECTING_A_TARGET}"))
)]
#[case::every_member(
    "{ group = \"chain\" }",
    Err("{ group = \"chain\" } is every member, only in a list of senders: one node is \
         { group, member } or { group, drawn }".to_owned())
)]
fn a_sessions_destination_may_be_a_groups_member_and_an_error_names_every_form(
    #[case] value: &str,
    #[case] expected: Result<Destination<NodeRef>, String>,
) {
    #[derive(serde::Deserialize)]
    struct Table {
        to: Destination<NodeRef>,
    }
    let read = toml::from_str::<Table>(&format!("to = {value}"))
        .map(|table| table.to)
        .map_err(|e| e.message().to_owned());
    assert_eq!(read, expected);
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
        TrafficKind::Broadcast => 9,
    }
}

#[test]
fn every_traffic_kind_is_read_by_its_name_and_printed_with_it() {
    for (i, &kind) in TrafficKind::VARIANTS.iter().enumerate() {
        assert_eq!(traffic_kind_index(kind), i, "TrafficKind::VARIANTS order");
    }
    skein_common::testing::assert_text_forms::<TrafficKind>(&[
        "ptt",
        "cot",
        "geochat",
        "video_source",
        "video_subscribe",
        "bulk",
        "internet",
        "tcp_tls",
        "probe",
        "broadcast",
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
            TrafficKind::Cot | TrafficKind::Geochat | TrafficKind::Broadcast => {
                "from = [1]\nevery_s = 30\nsize_b = 578"
            }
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

/// `s` seconds, above 0.
fn seconds(s: f64) -> PositiveSeconds {
    PositiveSeconds::try_from(s).expect("above 0")
}

#[test]
fn a_ptt_burst_is_shorter_than_its_period_and_a_directed_flow_joins_two_nodes() {
    let timing = PttTiming::new(seconds(2.5), seconds(20.0)).expect("shorter");
    assert_eq!(
        (timing.burst().get(), timing.every().get()),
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
        reports("broadcast", "[1, 3]"),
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
            "broadcast-13: broadcast from 1, 3, 578 B every 30 s",
        ]
    );
    let run = scenario.default_run();
    assert_eq!(run.traffic(), scenario.traffic());
}

#[rstest]
#[case::from_the_start_until_the_end(0, FlowLength::UntilTheEnd, 60.0)]
#[case::later_until_the_end(20, FlowLength::UntilTheEnd, 60.0)]
#[case::after_its_length(20, FlowLength::For(seconds(5.5)), 25.5)]
#[case::with_the_run_before_its_length(20, FlowLength::For(seconds(40.0)), 60.0)]
#[case::with_the_run_long_before_its_length(20, FlowLength::For(seconds(1e9)), 60.0)]
fn a_flow_ends_after_its_length_or_with_the_run(
    #[case] start: u64,
    #[case] length: FlowLength,
    #[case] end: f64,
) {
    let run = Duration::from_secs(60);
    let window = FlowWindow::new(Duration::from_secs(start), length);
    assert_eq!(window.end(run).as_secs_f64(), end);
}

/// A time of `s` seconds.
fn at(s: f64) -> Seconds {
    Seconds::try_from(s).expect("a time")
}

#[rstest]
#[case::the_whole_run(
    (None, None),
    Ok(FlowWindow::new(Duration::ZERO, FlowLength::UntilTheEnd))
)]
#[case::half_a_second_before_the_end(
    (Some(at(59.5)), Some(seconds(5.0))),
    Ok(FlowWindow::new(secs(59.5), FlowLength::For(seconds(5.0))))
)]
#[case::at_the_end(
    (Some(at(60.0)), None),
    Err("starts at 60 s, not before the end of the run (60 s)")
)]
#[case::long_after_the_end(
    (Some(at(1e9)), Some(seconds(5.0))),
    Err("starts at 1000000000 s, not before the end of the run (60 s)")
)]
fn a_window_starts_before_the_end_of_the_run(
    #[case] (start_s, duration_s): (Option<Seconds>, Option<PositiveSeconds>),
    #[case] expected: Result<FlowWindow, &str>,
) {
    let run = Duration::from_secs(60);
    assert_eq!(
        window(start_s, duration_s, run).map_err(|late| late.to_string()),
        expected.map_err(str::to_owned)
    );
}

#[rstest]
#[case::negative(-1, false)]
#[case::shorter_than_the_header(23, false)]
#[case::the_header_alone(24, true)]
#[case::a_probe(64, true)]
#[case::a_whole_frame(1472, true)]
#[case::more_than_a_frame(1473, false)]
#[case::beyond_a_u16(70_000, false)]
fn a_datagram_carries_the_header_and_fits_one_frame(#[case] n: i64, #[case] valid: bool) {
    assert_eq!(
        DatagramSize::try_from(n).map(DatagramSize::get).ok(),
        valid.then(|| u16::try_from(n).expect("small"))
    );
}

#[test]
fn a_probe_holds_the_header() {
    assert!(PROBE_SIZE.get() >= DATAGRAM_HEADER_BYTES);
}

#[rstest]
#[case::one_word("reroute", true)]
#[case::a_word_and_a_number("probe-1", true)]
#[case::letters_and_digits("a1-b2-c3", true)]
#[case::the_longest(&"a".repeat(251), true)]
#[case::one_byte_too_long(&"a".repeat(252), false)]
#[case::empty("", false)]
#[case::a_capital("Probe", false)]
#[case::an_underscore("probe_1", false)]
#[case::two_hyphens("probe--1", false)]
#[case::a_leading_hyphen("-probe", false)]
#[case::a_file_extension("probe.csv", false)]
#[case::a_path("a/b", false)]
fn a_flow_name_is_a_hyphenated_word_list_that_fits_a_file_name(
    #[case] name: &str,
    #[case] valid: bool,
) {
    assert_eq!(FlowName::try_from(name.to_owned()).is_ok(), valid);
}

#[test]
fn every_kinds_default_name_is_a_name() {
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
    skein_common::testing::assert_text_forms::<Transport>(&["tcp", "udp"]);
}
