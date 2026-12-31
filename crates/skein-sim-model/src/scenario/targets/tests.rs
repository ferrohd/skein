// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a table's targets (ADR-195): their forms as a scenario writes them, a group's draw
//! against the golden vectors of `tools/link-budget-reference`, and their resolution in a run.

use proptest::prelude::*;
use rstest::rstest;
use serde_json::Value as Json;
use skein_common::testing::node_id;

use super::*;

const VECTORS: &str = include_str!("../../../tests/fixtures/link-budget-v1.json");

fn name(text: &str) -> GroupName {
    GroupName::try_from(text.to_owned()).expect("a group name")
}

/// `value` read as the value of a TOML key, as a scenario's table holds it.
fn read<T: for<'de> Deserialize<'de>>(value: &str) -> Result<T, String> {
    #[derive(Deserialize)]
    struct Holder<T> {
        target: T,
    }
    toml::from_str::<Holder<T>>(&format!("target = {value}"))
        .map(|holder| holder.target)
        .map_err(|e| e.message().to_owned())
}

#[rstest]
#[case::one_word("chain", true)]
#[case::words_and_digits("squad-2", true)]
#[case::an_uppercase_letter("Chain", false)]
#[case::an_underscore("left_bell", false)]
#[case::a_double_hyphen("a--b", false)]
#[case::empty("", false)]
fn a_group_name_is_a_list_of_lowercase_words(#[case] text: &str, #[case] valid: bool) {
    assert_eq!(GroupName::try_from(text.to_owned()).is_ok(), valid);
}

#[test]
fn a_group_name_is_at_most_255_bytes() {
    let longest = "a".repeat(NAME_MAX_BYTES);
    assert!(GroupName::try_from(longest.clone()).is_ok());
    assert!(GroupName::try_from(longest + "a").is_err());
}

#[rstest]
#[case::a_node_id("7", NodeRef::Node(node_id(7)))]
#[case::the_first_member(
    "{ group = \"chain\", member = \"first\" }",
    NodeRef::Member { group: name("chain"), member: Member::First }
)]
#[case::the_last_member(
    "{ group = \"chain\", member = \"last\" }",
    NodeRef::Member { group: name("chain"), member: Member::Last }
)]
#[case::a_member_by_its_index_from_0(
    "{ group = \"chain\", member = 0 }",
    NodeRef::Member { group: name("chain"), member: Member::At(0) }
)]
#[case::the_highest_index(
    "{ member = 253, group = \"chain\" }",
    NodeRef::Member { group: name("chain"), member: Member::At(253) }
)]
#[case::the_first_drawn(
    "{ group = \"field\", drawn = 1 }",
    NodeRef::Drawn { group: name("field"), rank: Rank::try_from(1).expect("a rank") }
)]
#[case::the_highest_rank(
    "{ group = \"field\", drawn = 254 }",
    NodeRef::Drawn { group: name("field"), rank: Rank::try_from(254).expect("a rank") }
)]
fn a_target_names_a_node_or_a_member(#[case] value: &str, #[case] expected: NodeRef) {
    assert_eq!(read::<NodeRef>(value), Ok(expected));
}

#[rstest]
#[case::node_0("0")]
#[case::node_255("255")]
#[case::every_member_where_one_node_goes("{ group = \"field\" }")]
#[case::a_member_and_a_draw("{ group = \"field\", member = 0, drawn = 1 }")]
#[case::no_group("{ member = \"first\" }")]
#[case::an_unknown_key("{ group = \"field\", node = 1 }")]
#[case::a_place_that_is_no_keyword("{ group = \"chain\", member = \"middle\" }")]
#[case::an_index_past_the_most_members("{ group = \"chain\", member = 254 }")]
#[case::a_negative_index("{ group = \"chain\", member = -1 }")]
#[case::rank_0("{ group = \"field\", drawn = 0 }")]
#[case::a_rank_past_the_most_members("{ group = \"field\", drawn = 255 }")]
#[case::a_group_name_with_capitals("{ group = \"Field\", drawn = 1 }")]
#[case::a_string("\"chain\"")]
fn a_target_that_names_no_node_is_refused(#[case] value: &str) {
    assert!(read::<NodeRef>(value).is_err(), "{value}");
}

#[rstest]
#[case::a_node_id("3", SenderRef::One(NodeRef::Node(node_id(3))))]
#[case::every_member("{ group = \"field\" }", SenderRef::Every(name("field")))]
#[case::one_member(
    "{ group = \"field\", member = \"last\" }",
    SenderRef::One(NodeRef::Member { group: name("field"), member: Member::Last })
)]
fn a_sender_is_a_node_or_every_member_of_a_group(#[case] value: &str, #[case] expected: SenderRef) {
    assert_eq!(read::<SenderRef>(value), Ok(expected));
}

#[test]
fn every_member_names_its_group_where_one_node_is_needed() {
    let message = read::<NodeRef>("{ group = \"field\" }").expect_err("refused");
    assert!(message.contains("only in a list of senders"), "{message}");
}

fn ids(json: &Json) -> Vec<NodeId> {
    json.as_array()
        .expect("IDs")
        .iter()
        .map(|id| node_id(u8::try_from(id.as_u64().expect("an ID")).expect("a byte")))
        .collect()
}

#[test]
fn a_draw_ranks_the_members_as_the_reference() {
    let json: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    let cases = json["draws"].as_array().expect("draws");
    assert_eq!(cases.len(), 5);
    for case in cases {
        let seed = Seed::from(case["seed"].as_u64().expect("seed"));
        assert_eq!(
            drawn(seed, &ids(&case["members"])),
            ids(&case["ranked"]),
            "{case}"
        );
    }
}

#[test]
fn a_draw_ranks_the_highest_score_first_and_the_lower_id_first_on_a_tie() {
    let mut scored = [
        (5, node_id(9)),
        (u64::MAX, node_id(4)),
        (5, node_id(2)),
        (0, node_id(1)),
        (u64::MAX, node_id(7)),
    ];
    rank_by_score(&mut scored);
    let order: Vec<u8> = scored.iter().map(|(_, node)| node.get()).collect();
    assert_eq!(order, [4, 7, 2, 9, 1]);
}

#[test]
fn a_draw_depends_on_the_seed() {
    let members: Vec<NodeId> = (1..=20).map(node_id).collect();
    assert_ne!(
        drawn(Seed::from(1), &members),
        drawn(Seed::from(2), &members)
    );
}

proptest! {
    #[test]
    fn a_draw_keeps_the_order_of_the_members_two_runs_share(
        seed in any::<u64>(),
        smaller in prop::collection::btree_set(1..=254_u8, 1..20),
        more in prop::collection::btree_set(1..=254_u8, 0..40),
    ) {
        let smaller: Vec<NodeId> = smaller.into_iter().map(node_id).collect();
        let larger: Vec<NodeId> = smaller
            .iter()
            .copied()
            .chain(more.into_iter().map(node_id))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let seed = Seed::from(seed);
        let kept: Vec<NodeId> = drawn(seed, &larger)
            .into_iter()
            .filter(|node| smaller.contains(node))
            .collect();
        prop_assert_eq!(kept, drawn(seed, &smaller));
    }
}

/// A run's roster: group `chain` of members 3–7, group `field` of 10–19, an unnamed group's 20–21.
fn roster(names: &[GroupName; 2]) -> Roster<'_> {
    let chain: Vec<NodeId> = (3..=7).map(node_id).collect();
    let field: Vec<NodeId> = (10..=19).map(node_id).collect();
    let unnamed = [node_id(20), node_id(21)];
    let members = chain.iter().chain(&field).chain(&unnamed).copied();
    Roster::new(
        members.collect::<Vec<_>>(),
        [(&names[0], chain.clone()), (&names[1], field.clone())],
        Seed::from(1),
    )
}

fn names() -> [GroupName; 2] {
    [name("chain"), name("field")]
}

fn member(group: &str, member: Member) -> NodeRef {
    NodeRef::Member {
        group: name(group),
        member,
    }
}

fn rank(group: &str, rank: u8) -> NodeRef {
    NodeRef::Drawn {
        group: name(group),
        rank: Rank::try_from(i64::from(rank)).expect("a rank"),
    }
}

#[rstest]
#[case::a_node_of_the_nodes(NodeRef::Node(node_id(1)), 1)]
#[case::a_node_of_no_one_left_for_the_tables_check(NodeRef::Node(node_id(99)), 99)]
#[case::a_chains_first(member("chain", Member::First), 3)]
#[case::a_chains_last(member("chain", Member::Last), 7)]
#[case::a_member_by_its_index(member("chain", Member::At(2)), 5)]
#[case::the_last_index(member("chain", Member::At(4)), 7)]
fn a_target_resolves_to_its_node(#[case] target: NodeRef, #[case] expected: u8) {
    let names = names();
    assert_eq!(roster(&names).node(&target), Ok(node_id(expected)));
}

#[rstest]
#[case::a_members_id(NodeRef::Node(node_id(4)), "not-a-node")]
#[case::a_member_of_an_unnamed_group(NodeRef::Node(node_id(20)), "not-a-node")]
#[case::a_group_of_no_name(member("bell", Member::First), "not-a-group")]
#[case::an_index_past_the_last(member("chain", Member::At(5)), "no-member")]
#[case::a_rank_past_the_last(rank("chain", 6), "too-few-to-draw")]
fn a_target_that_names_no_node_of_the_run_is_refused(
    #[case] target: NodeRef,
    #[case] expected: &str,
) {
    let names = names();
    let problem = roster(&names).node(&target).expect_err("refused");
    assert_eq!(problem.kind(), expected, "{problem}");
}

#[test]
fn an_empty_group_has_no_first_or_last() {
    let group = name("empty");
    let roster = Roster::new([], [(&group, Vec::new())], Seed::from(1));
    for place in [Member::First, Member::Last, Member::At(0)] {
        let problem = roster.node(&member("empty", place)).expect_err("no member");
        assert_eq!(problem.kind(), "no-member");
    }
}

#[test]
fn drawn_members_are_the_groups_draw_in_rank_order() {
    let names = names();
    let roster = roster(&names);
    let field: Vec<NodeId> = (10..=19).map(node_id).collect();
    let order = drawn(Seed::from(1), &field);
    for (i, expected) in order.iter().enumerate() {
        let n = u8::try_from(i + 1).expect("a rank");
        assert_eq!(roster.node(&rank("field", n)), Ok(*expected));
    }
    // Every rank a distinct member.
    let mut sorted = order.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted, field);
}

#[test]
fn a_resolver_records_each_member_named_once_in_order() {
    let names = names();
    let roster = roster(&names);
    let mut resolver = Resolver::new(&roster);
    let last = member("chain", Member::Last);
    let first_drawn = rank("field", 1);
    for target in [&last, &NodeRef::Node(node_id(1)), &first_drawn, &last] {
        resolver.node(target).expect("a node");
    }
    let every = resolver
        .senders(&[SenderRef::Every(name("chain"))])
        .expect("the chain");
    assert_eq!(every, (3..=7).map(node_id).collect::<Vec<_>>());
    let drawn_node = roster.node(&first_drawn).expect("a node");
    assert_eq!(
        resolver.into_named(),
        [(last, node_id(7)), (first_drawn, drawn_node)]
    );
}

#[test]
fn senders_are_their_nodes_in_order_each_group_in_id_order() {
    let names = names();
    let roster = roster(&names);
    let mut resolver = Resolver::new(&roster);
    let senders = [
        SenderRef::One(NodeRef::Node(node_id(1))),
        SenderRef::Every(name("chain")),
        SenderRef::One(member("field", Member::First)),
    ];
    assert_eq!(
        resolver.senders(&senders),
        Ok([1, 3, 4, 5, 6, 7, 10].map(node_id).to_vec())
    );
    let unknown = resolver.senders(&[SenderRef::Every(name("bell"))]);
    assert_eq!(
        unknown.map_err(|problem| problem.kind()),
        Err("not-a-group")
    );
}
