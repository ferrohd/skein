// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a scenario's tables whose targets are group members (ADR-195): each run resolves them
//! against its own members; the default run's are checked when the scenario loads, at each table's
//! line, and a run of another size when it is built.

use rstest::rstest;
use skein_common::identity::NodeId;
use skein_common::testing::node_id;

use crate::scenario::tests::{errors_by_table, parse, with_tables};
use crate::scenario::{Action, Scenario, SizeError, Traffic};
use crate::testing::{node_count, static_node};

/// Node 1 with an EUD, a `chain` of the rest 70 m apart with EUDs, and a `field` of 3 on the ground;
/// 6 nodes by default, so a chain of 2.
fn base() -> String {
    format!(
        "node_count = 6\n[settings]\nnode.mounting = \"ground\"\n{}eud = {{ attached = true }}\n\
         [[groups]]\nname = \"field\"\ncount = 3\n\
         placement = {{ kind = \"grid\", origin = [0.0, 500.0], spacing_m = 50.0, height_m = 1.5 }}\n\
         [[groups]]\nname = \"chain\"\ncount = \"rest\"\neud = {{ attached = true }}\n\
         placement = {{ kind = \"chain\", start = [100.0, 0.0], spacing_m = 70.0, height_m = 1.5 }}\n",
        static_node(1, 0.0)
    )
}

fn scenario(tables: &[String]) -> Scenario {
    let (text, _) = with_tables(&base(), tables);
    parse(&text).unwrap_or_else(|e| panic!("{e:?}\n{text}"))
}

fn event(at: f64, kind: &str, target: &str) -> String {
    format!("[[events]]\nat_s = {at}\nkind = \"{kind}\"\nnode = {target}\n")
}

fn link(at: f64, kind: &str, a: &str, b: &str) -> String {
    format!("[[events]]\nat_s = {at}\nkind = \"{kind}\"\nnodes = [{a}, {b}]\n")
}

fn probe(from: &str, to: &str) -> String {
    format!("[[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = {from}\nto = {to}\n")
}

const FIRST: &str = "{ group = \"chain\", member = \"first\" }";
const LAST: &str = "{ group = \"chain\", member = \"last\" }";

#[test]
fn a_chains_ends_follow_the_runs_size() {
    let scenario = scenario(&[probe(FIRST, LAST), event(10.0, "crash", LAST)]);
    // Node 1, then the field (2, 3, 4), then the chain: 5 and 6 by default, 5 to 9 in a run of 9.
    let ends = |run: &crate::scenario::Run| {
        let traffic = run.traffic()[0].traffic();
        let Traffic::Probe(directed) = traffic else {
            panic!("{traffic:?}")
        };
        (directed.sender(), directed.receiver())
    };
    let default = scenario.default_run();
    assert_eq!(ends(&default), (node_id(5), node_id(6)));
    let larger = scenario.run_of(node_count(9)).expect("a run of 9");
    assert_eq!(ends(&larger), (node_id(5), node_id(9)));
    assert_eq!(
        larger.events()[0].action,
        Action::Power {
            node: node_id(9),
            change: crate::scenario::PowerChange::Crash,
        }
    );
}

#[test]
fn a_run_lists_the_members_its_tables_name_once_the_events_first() {
    let scenario = scenario(&[
        probe(FIRST, LAST),
        event(10.0, "crash", LAST),
        event(20.0, "node_up", LAST),
        event(30.0, "reboot", "{ group = \"field\", drawn = 1 }"),
    ]);
    let run = scenario.default_run();
    let named: Vec<String> = run
        .named()
        .iter()
        .map(|(target, node)| format!("{target}: {node}"))
        .collect();
    let drawn = run.events()[2].action;
    let Action::Power { node: drawn, .. } = drawn else {
        panic!("{drawn:?}")
    };
    // The events' tables first, then the flows', each in file order.
    assert_eq!(
        named,
        [
            "chain member last: 6".to_owned(),
            format!("field drawn 1: {drawn}"),
            "chain member first: 5".to_owned(),
        ]
    );
    assert!((2..=4).contains(&drawn.get()), "a field member: {drawn}");
}

#[test]
fn one_rank_is_one_node_in_every_table_and_two_are_two() {
    let first = "{ group = \"field\", drawn = 1 }";
    let second = "{ group = \"field\", drawn = 2 }";
    let scenario = scenario(&[
        event(10.0, "crash", first),
        event(10.0, "crash", second),
        event(20.0, "node_up", first),
        event(20.0, "node_up", second),
    ]);
    let nodes: Vec<_> = scenario
        .default_run()
        .events()
        .iter()
        .map(|event| {
            let Action::Power { node, .. } = event.action else {
                panic!("{event:?}")
            };
            node
        })
        .collect();
    assert_eq!(nodes[0], nodes[2]);
    assert_eq!(nodes[1], nodes[3]);
    assert_ne!(nodes[0], nodes[1]);
}

#[test]
fn every_member_of_a_group_sends_in_id_order() {
    let scenario = scenario(&["[[traffic]]\nkind = \"broadcast\"\n\
         from = [1, { group = \"chain\" }]\nevery_s = 5\nsize_b = 100\n"
        .to_owned()]);
    let senders = |run: &crate::scenario::Run| {
        let traffic = run.traffic()[0].traffic();
        let Traffic::Broadcast(reports) = traffic else {
            panic!("{traffic:?}")
        };
        reports.from().iter().map(NodeId::get).collect::<Vec<_>>()
    };
    assert_eq!(senders(&scenario.default_run()), [1, 5, 6]);
    let larger = scenario.run_of(node_count(8)).expect("a run of 8");
    assert_eq!(senders(&larger), [1, 5, 6, 7, 8]);
}

#[test]
fn an_assert_names_a_member() {
    let scenario = scenario(&[
        probe(FIRST, LAST),
        format!(
            "[[assert]]\nmetric = \"formation_s\"\nnode = {LAST}\nthresholds = [\"max <= 30\"]\n"
        ),
    ]);
    let shown = scenario.default_run().asserts()[0].to_string();
    assert!(shown.contains("node 6"), "{shown}");
    let larger = scenario.run_of(node_count(10)).expect("a run of 10");
    let shown = larger.asserts()[0].to_string();
    assert!(shown.contains("node 10"), "{shown}");
}

#[rstest]
#[case::a_group_of_no_name(
    vec![event(10.0, "crash", "{ group = \"bell\", member = 0 }")], vec![("not-a-group", 0)]
)]
#[case::an_index_past_the_default_runs_members(
    vec![event(10.0, "crash", "{ group = \"chain\", member = 2 }")], vec![("no-member", 0)]
)]
#[case::a_rank_past_the_groups_members(
    vec![event(10.0, "crash", "{ group = \"field\", drawn = 4 }")], vec![("too-few-to-draw", 0)]
)]
#[case::a_members_id(vec![event(10.0, "crash", "5")], vec![("not-a-node", 0)])]
#[case::every_member_where_one_node_goes(
    vec![event(10.0, "crash", "{ group = \"chain\" }")], vec![("toml", 0)]
)]
#[case::an_unread_target_leaves_the_rest_of_the_timeline_checked(
    vec![
        event(10.0, "crash", "{ group = \"bell\", member = 0 }"),
        event(20.0, "node_up", "1"),
    ],
    vec![("not-a-group", 0), ("power-state", 1)]
)]
#[case::the_same_member_by_two_names(
    vec![
        event(10.0, "crash", "{ group = \"chain\", member = 1 }"),
        event(20.0, "crash", LAST),
    ],
    vec![("power-state", 1)]
)]
#[case::a_link_from_a_member_to_itself(
    vec![link(10.0, "link_cut", LAST, "{ group = \"chain\", member = 1 }")],
    vec![("link-to-itself", 0)]
)]
#[case::a_flow_from_a_member_without_an_eud(
    vec![probe("{ group = \"field\", member = \"first\" }", LAST)], vec![("no-eud", 0)]
)]
#[case::a_flow_whose_target_does_not_resolve_leaves_the_flows_unchecked(
    vec![
        probe("{ group = \"bell\", member = 0 }", LAST),
        probe("1", "1"),
    ],
    vec![("not-a-group", 0)]
)]
#[case::an_assert_of_a_member_past_the_last(
    vec![
        probe(FIRST, LAST),
        "[[assert]]\nmetric = \"peers\"\nnode = { group = \"chain\", member = 9 }\n\
         thresholds = [\"min >= 1\"]\n".to_owned(),
    ],
    vec![("no-member", 1)]
)]
fn a_target_that_names_no_node_of_the_default_run_is_reported_at_its_table(
    #[case] tables: Vec<String>,
    #[case] expected: Vec<(&str, usize)>,
) {
    let (text, lines) = with_tables(&base(), &tables);
    assert_eq!(errors_by_table(&text, &lines), expected, "{text}");
}

#[test]
fn a_group_name_used_twice_is_reported_at_its_name() {
    let text = format!(
        "{}{}[[groups]]\nname = \"a\"\ncount = 1\n\
         placement = {{ kind = \"chain\", start = [0.0, 0.0], spacing_m = 10.0, height_m = 1.5 }}\n\
         [[groups]]\nname = \"a\"\ncount = 1\n\
         placement = {{ kind = \"chain\", start = [0.0, 50.0], spacing_m = 10.0, height_m = 1.5 }}\n",
        crate::scenario::tests::HEAD,
        "node_count = 2\n"
    );
    assert_eq!(
        crate::scenario::tests::errors(&text),
        [("duplicate-group-name", Some(10))]
    );
}

#[rstest]
// The chain has 1 member in a run of 5, 2 by default.
#[case::an_index_past_a_smaller_runs_members(
    vec![event(10.0, "crash", "{ group = \"chain\", member = 1 }")], 5, "no-member"
)]
#[case::two_names_of_one_member_in_a_smaller_run(
    vec![event(10.0, "crash", FIRST), event(20.0, "crash", LAST)], 5, "power-state"
)]
#[case::a_flow_from_a_member_to_itself_in_a_smaller_run(
    vec![probe(FIRST, LAST)], 5, "flow-to-itself"
)]
fn a_run_of_another_size_whose_targets_fail_names_the_first_table(
    #[case] tables: Vec<String>,
    #[case] size: u8,
    #[case] expected: &str,
) {
    let scenario = scenario(&tables);
    let error = scenario.run_of(node_count(size)).expect_err("refused");
    let SizeError::Table(table) = &error else {
        panic!("{error:?}")
    };
    assert_eq!(table.kind(), expected, "{error}");
}

#[test]
fn a_run_of_another_size_names_its_table_in_its_error() {
    let scenario = scenario(&[
        event(10.0, "crash", "{ group = \"chain\", member = 1 }"),
        probe("1", "{ group = \"chain\", member = 1 }"),
    ]);
    let error = scenario.run_of(node_count(5)).expect_err("refused");
    assert_eq!(error.to_string(), "the [[events]] table 1");
    let source = std::error::Error::source(&error)
        .expect("a source")
        .to_string();
    assert_eq!(source, "group chain has 1 member(s): none is member 1");
}
