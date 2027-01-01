// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the routing metrics on hand-made dumps, worked out by hand.

use rstest::rstest;
use skein_common::radio::Band::{Mesh5, Mesh24};
use skein_common::testing::{node_id, secs};

use super::*;
use crate::ids::Link;
use crate::scenario::{Acted, EventKind};
use crate::testing::played;
use crate::verdict::test_support::{NONE, rate, window};

/// Node `node`'s dump at `t` s: its route to each originator, through a next hop on a band.
fn dump(t: f64, node: u8, routes: &[(u8, u8, Band)]) -> Vec<RouteSample> {
    routes
        .iter()
        .map(|&(originator, next_hop, band)| RouteSample {
            t: secs(t),
            node: node_id(node),
            originator: node_id(originator),
            next_hop: node_id(next_hop),
            band,
        })
        .collect()
}

fn tables(dumps: &[Vec<RouteSample>]) -> Tables {
    Tables::of(&dumps.concat())
}

fn nodes(ids: &[u8]) -> BTreeSet<NodeId> {
    ids.iter().map(|&n| node_id(n)).collect()
}

/// `route_switch_s`'s values, without their times, which
/// `a_switch_is_at_its_events_start_and_a_loop_at_its_seconds` tests.
fn route_switch(
    tables: &Tables,
    events: &[PlayedEvent],
    cause: SwitchCause,
    routes: Routes,
    window: Window,
) -> Vec<f64> {
    super::route_switch(tables, events, cause, routes, window)
        .into_iter()
        .map(|(_, value)| value)
        .collect()
}

/// A rate's yes, of all its samples.
const EVERY_ROUTE: Routes = Routes {
    node: None,
    originator: None,
};

#[test]
fn a_node_has_formed_at_its_first_dump_with_a_route_to_every_other_node() {
    let tables = tables(&[
        dump(1.2, 1, &[(2, 2, Mesh24)]),
        dump(2.2, 1, &[(2, 2, Mesh24), (3, 2, Mesh24)]),
        dump(3.2, 1, &[(2, 2, Mesh24)]),
        dump(1.1, 2, &[(1, 1, Mesh24), (3, 3, Mesh24)]),
        // Node 3 never hears node 2.
        dump(1.3, 3, &[(1, 2, Mesh24)]),
        dump(5.3, 3, &[(1, 2, Mesh24)]),
    ]);
    let run = nodes(&[1, 2, 3]);
    let formed = |node, window| formation(&tables, &run, node, window);
    assert_eq!(
        formed(None, window(0.0, 60.0)),
        [2.2, 1.1, f64::INFINITY],
        "from t = 0"
    );
    // From 2 s: node 1's next full dump is the one at 2.2 s, node 2's none.
    let from_2 = formed(None, window(2.0, 60.0));
    assert!((from_2[0] - 0.2).abs() < 1e-9, "{from_2:?}");
    assert_eq!(from_2[1..], [f64::INFINITY, f64::INFINITY]);
    assert_eq!(
        formed(Some(node_id(2)), window(0.0, 60.0)),
        [1.1],
        "node 2 alone"
    );
    assert_eq!(
        formed(Some(node_id(1)), window(0.0, 2.0)),
        [f64::INFINITY],
        "ends before"
    );
    assert_eq!(
        formation(&tables, &nodes(&[1]), None, window(0.0, 60.0)),
        [0.0],
        "a node alone has nothing to wait for"
    );
}

/// An event at `at` s.
fn event(at: f64, kind: EventKind, on: Acted, band: Option<Band>) -> PlayedEvent {
    played(secs(at), kind, on, band)
}

fn link(a: u8, b: u8) -> Acted {
    Acted::Link(Link::new(node_id(a), node_id(b)).expect("two nodes"))
}

#[test]
fn a_route_over_a_cut_link_switches_at_the_first_dump_that_goes_another_way_or_never() {
    let tables = tables(&[
        // Node 1 to 3: direct, then the same way twice, then through 2.
        dump(9.5, 1, &[(2, 2, Mesh24), (3, 3, Mesh5)]),
        dump(10.5, 1, &[(2, 2, Mesh24), (3, 3, Mesh5)]),
        dump(11.5, 1, &[(2, 2, Mesh24)]),
        dump(12.5, 1, &[(2, 2, Mesh24), (3, 2, Mesh5)]),
        // Node 3 to 1: direct, then gone for good: not switched.
        dump(9.6, 3, &[(1, 1, Mesh5), (2, 2, Mesh24)]),
        dump(10.6, 3, &[(2, 2, Mesh24)]),
        dump(12.6, 3, &[(2, 2, Mesh24)]),
        // Node 2's routes do not cross the link.
        dump(9.7, 2, &[(1, 1, Mesh24), (3, 3, Mesh24)]),
        dump(10.7, 2, &[(1, 1, Mesh24), (3, 1, Mesh24)]),
    ]);
    let cut = [event(10.0, EventKind::LinkCut, link(1, 3), None)];
    let switch = |routes, window| route_switch(&tables, &cut, SwitchCause::LinkCut, routes, window);
    assert_eq!(switch(EVERY_ROUTE, window(0.0, 60.0)), [2.5, f64::INFINITY]);
    let node_3 = Routes {
        node: Some(node_id(3)),
        originator: None,
    };
    assert_eq!(switch(node_3, window(0.0, 60.0)), [f64::INFINITY]);
    let to_2 = Routes {
        node: None,
        originator: Some(node_id(2)),
    };
    assert_eq!(
        switch(to_2, window(0.0, 60.0)),
        NONE,
        "no route to 2 crossed the link"
    );
    assert_eq!(
        switch(EVERY_ROUTE, window(0.0, 12.0)),
        [f64::INFINITY, f64::INFINITY],
        "the window ends before node 1's switch"
    );
    assert_eq!(
        switch(EVERY_ROUTE, window(11.0, 60.0)),
        NONE,
        "the cut is before the window"
    );
    assert_eq!(
        route_switch(
            &tables,
            &cut,
            SwitchCause::LinkDegrade,
            EVERY_ROUTE,
            window(0.0, 60.0)
        ),
        NONE,
        "no degradation"
    );
}

#[test]
fn a_route_over_a_gray_link_switches_when_it_goes_another_way_and_one_that_stays_never_does() {
    // ADR-213: the diamond's 1–2 turns gray at 120 s. Node 1's route to 5 stays on 2 for two dumps,
    // then goes through 3; its route to 2 and node 2's to 1 stay on the gray link: never switched.
    let tables = tables(&[
        dump(119.5, 1, &[(2, 2, Mesh5), (5, 2, Mesh5)]),
        dump(120.5, 1, &[(2, 2, Mesh5), (5, 2, Mesh5)]),
        dump(121.5, 1, &[(2, 2, Mesh5), (5, 2, Mesh24)]),
        dump(124.5, 1, &[(2, 2, Mesh5), (5, 3, Mesh24)]),
        dump(119.6, 2, &[(1, 1, Mesh24)]),
        dump(124.6, 2, &[(1, 1, Mesh24)]),
    ]);
    let gray = [event(120.0, EventKind::LinkGray, link(1, 2), None)];
    let to_5 = Routes {
        node: Some(node_id(1)),
        originator: Some(node_id(5)),
    };
    let switch = |routes| {
        route_switch(
            &tables,
            &gray,
            SwitchCause::LinkGray,
            routes,
            window(0.0, 480.0),
        )
    };
    // Another band through 2 is still over the gray link: the switch is at 3's dump.
    assert_eq!(switch(to_5), [4.5]);
    assert_eq!(switch(EVERY_ROUTE), [f64::INFINITY, 4.5, f64::INFINITY]);
}

#[test]
fn a_cut_on_one_band_takes_only_that_bands_routes_and_another_band_is_another_way() {
    let tables = tables(&[
        dump(19.0, 1, &[(2, 2, Mesh5), (3, 3, Mesh5)]),
        dump(19.0, 2, &[(1, 1, Mesh24)]),
        dump(21.0, 1, &[(2, 2, Mesh24), (3, 3, Mesh5)]),
        dump(23.0, 1, &[(2, 2, Mesh24), (3, 3, Mesh24)]),
    ]);
    let cut = |band| [event(20.0, EventKind::LinkCut, link(1, 2), Some(band))];
    // On mesh5: node 1's route to 2 moves to mesh24 at 21 s; node 2's route was on mesh24.
    assert_eq!(
        route_switch(
            &tables,
            &cut(Mesh5),
            SwitchCause::LinkCut,
            EVERY_ROUTE,
            window(0.0, 60.0)
        ),
        [1.0]
    );
    // On mesh24: node 2's route to 1, which no dump after shows.
    assert_eq!(
        route_switch(
            &tables,
            &cut(Mesh24),
            SwitchCause::LinkCut,
            EVERY_ROUTE,
            window(0.0, 60.0)
        ),
        [f64::INFINITY]
    );
}

#[test]
fn a_crash_takes_every_other_nodes_routes_through_the_node_but_those_to_it() {
    let tables = tables(&[
        dump(29.0, 1, &[(2, 2, Mesh24), (3, 2, Mesh24), (4, 4, Mesh24)]),
        dump(29.0, 3, &[(1, 2, Mesh5), (2, 2, Mesh5)]),
        dump(29.0, 2, &[(1, 1, Mesh24), (3, 3, Mesh5)]),
        dump(31.0, 1, &[(3, 4, Mesh24), (4, 4, Mesh24)]),
        dump(34.0, 3, &[(1, 4, Mesh5)]),
    ]);
    let crashes = [
        event(30.0, EventKind::Crash, Acted::Node(node_id(2)), None),
        event(33.0, EventKind::Crash, Acted::Node(node_id(2)), None),
    ];
    let switch = |cause| route_switch(&tables, &crashes, cause, EVERY_ROUTE, window(0.0, 60.0));
    // The first crash: 1 to 3 at 31 s; 3 to 1 not before the second crash at 33 s. The second:
    // node 1's last dump before it goes another way; 3 to 1 at 34 s.
    assert_eq!(switch(SwitchCause::Crash), [1.0, f64::INFINITY, 1.0]);
    assert_eq!(switch(SwitchCause::NodeDown), NONE, "no node_down");
}

#[test]
fn a_route_change_is_another_next_hop_or_band_between_two_dumps_that_hold_the_route() {
    let tables = tables(&[
        dump(1.0, 1, &[(2, 2, Mesh24), (3, 3, Mesh5)]),
        dump(2.0, 1, &[(2, 2, Mesh24), (3, 3, Mesh5)]),
        // Lost, and found again the same way: no change.
        dump(3.0, 1, &[(2, 2, Mesh24)]),
        dump(4.0, 1, &[(2, 2, Mesh24), (3, 3, Mesh5)]),
        // Another band, then another next hop, then back.
        dump(5.0, 1, &[(2, 2, Mesh24), (3, 3, Mesh24)]),
        dump(6.0, 1, &[(2, 2, Mesh24), (3, 2, Mesh24)]),
        dump(7.0, 1, &[(2, 2, Mesh24), (3, 3, Mesh5)]),
        dump(2.0, 2, &[(1, 1, Mesh24)]),
        // After the window.
        dump(130.0, 1, &[(2, 3, Mesh24)]),
    ]);
    let changes = |routes| route_changes(&tables, routes, window(0.0, 120.0));
    assert_eq!(changes(EVERY_ROUTE), [0.0, 1.5, 0.0], "per minute of 2");
    let node_1_to_3 = Routes {
        node: Some(node_id(1)),
        originator: Some(node_id(3)),
    };
    assert_eq!(changes(node_1_to_3), [1.5]);
    assert_eq!(
        route_changes(&tables, EVERY_ROUTE, window(4.5, 64.5)),
        [0.0, 2.0],
        "two changes in a minute"
    );
}

/// Each node's next hop, `(node, next hop)`.
fn next(hops: &[(u8, u8)]) -> BTreeMap<NodeId, NodeId> {
    hops.iter()
        .map(|&(node, hop)| (node_id(node), node_id(hop)))
        .collect()
}

#[rstest]
#[case::two_nodes_through_each_other(&[(1, 2), (2, 1)], vec![vec![1, 2]])]
#[case::a_way_to_the_originator(&[(1, 2), (2, 3), (4, 3)], vec![])]
#[case::three_nodes_round(&[(1, 2), (2, 4), (4, 1)], vec![vec![1, 2, 4]])]
#[case::a_way_in_that_is_not_on_it(&[(5, 1), (1, 2), (2, 1)], vec![vec![1, 2]])]
#[case::two_apart(&[(1, 2), (2, 1), (4, 5), (5, 4)], vec![vec![1, 2], vec![4, 5]])]
#[case::a_way_to_a_node_without_a_route(&[(1, 2), (4, 1)], vec![])]
fn a_loop_is_next_hops_that_come_back_to_a_node_before_the_originator(
    #[case] hops: &[(u8, u8)],
    #[case] expected: Vec<Vec<u8>>,
) {
    let expected: BTreeSet<Cycle> = expected.iter().map(|cycle| nodes(cycle)).collect();
    assert_eq!(loops(node_id(3), &next(hops)), expected);
}

/// A snapshot at `t` s of every node's next hop towards 3, `(node, next hop)`, on `mesh24`.
fn towards_3(t: f64, hops: &[(u8, u8)]) -> Vec<RouteSample> {
    hops.iter()
        .flat_map(|&(node, hop)| dump(t, node, &[(3, hop, Mesh24)]))
        .collect()
}

/// Second 5's snapshot: 1, 2 and 4 send to 3 round a loop, 1 → 2 → 4 → 1; 5 straight to 3.
fn a_loop_in_second_5() -> Vec<RouteSample> {
    towards_3(5.1, &[(1, 2), (2, 4), (4, 1), (5, 3)])
}

#[rstest]
// The same loop, which outlasted the second between the snapshots: counted, at the second one's.
#[case::of_the_same_nodes_the_second_after(
    a_loop_in_second_5(),
    towards_3(6.1, &[(1, 2), (2, 4), (4, 1), (5, 3)]),
    &[(5, false), (6, true)]
)]
#[case::of_the_same_nodes_round_the_other_way(
    a_loop_in_second_5(),
    towards_3(6.1, &[(1, 4), (4, 2), (2, 1), (5, 3)]),
    &[(5, false), (6, true)]
)]
#[case::that_loses_a_node(
    a_loop_in_second_5(),
    towards_3(6.1, &[(1, 2), (2, 1), (4, 3), (5, 3)]),
    &[(5, false), (6, true)]
)]
#[case::that_gains_a_node(
    towards_3(5.1, &[(1, 2), (2, 1), (4, 3), (5, 3)]),
    towards_3(6.1, &[(1, 2), (2, 4), (4, 1), (5, 3)]),
    &[(5, false), (6, true)]
)]
// A transient loop of convergence (04 §6.3): seen once.
#[case::gone_the_second_after(
    a_loop_in_second_5(),
    towards_3(6.1, &[(1, 3), (2, 3), (4, 3), (5, 3)]),
    &[(5, false), (6, false)]
)]
// A front moving on pair by pair: each loop shares one node with the one before.
#[case::a_front_moving_on_pair_by_pair(
    towards_3(5.1, &[(1, 2), (2, 1), (4, 3), (5, 3)]),
    towards_3(6.1, &[(1, 3), (2, 4), (4, 2), (5, 3)]),
    &[(5, false), (6, false)]
)]
#[case::moved_to_other_nodes(
    a_loop_in_second_5(),
    towards_3(6.1, &[(1, 3), (2, 3), (4, 5), (5, 4)]),
    &[(5, false), (6, false)]
)]
#[case::of_the_same_nodes_towards_another_originator(
    a_loop_in_second_5(),
    [
        towards_3(6.1, &[(1, 3), (2, 3), (4, 3), (5, 3)]),
        dump(6.1, 1, &[(5, 2, Mesh24)]),
        dump(6.1, 2, &[(5, 4, Mesh24)]),
        dump(6.1, 4, &[(5, 1, Mesh24)]),
    ].concat(),
    &[(5, false), (6, false)]
)]
// Second 6 has no snapshot: nothing shows the loop lasted through it.
#[case::two_seconds_later(
    a_loop_in_second_5(),
    towards_3(7.1, &[(1, 2), (2, 4), (4, 1), (5, 3)]),
    &[(5, false), (7, false)]
)]
fn a_loop_counts_only_if_the_snapshot_of_the_second_after_has_it_too(
    #[case] first: Vec<RouteSample>,
    #[case] after: Vec<RouteSample>,
    #[case] expected: &[(u64, bool)],
) {
    let tables = tables(&[first, after]);
    let expected = expected
        .iter()
        .map(|&(second, looped)| (Duration::from_secs(second), looped))
        .collect();
    assert_eq!(
        looped(
            &tables,
            &nodes(&[1, 2, 3, 4, 5]),
            Some(node_id(3)),
            window(0.0, 60.0)
        ),
        YesNo(expected)
    );
}

#[test]
fn a_snapshot_has_each_nodes_last_dump_in_its_second() {
    let run = nodes(&[1, 2, 3]);
    // Node 1 dumps twice in each second: with node 2's route, its first makes a loop.
    let first_loops = tables(&[
        dump(5.1, 1, &[(3, 2, Mesh24)]),
        dump(5.5, 2, &[(3, 1, Mesh24)]),
        dump(5.9, 1, &[(3, 3, Mesh24)]),
        dump(6.1, 1, &[(3, 2, Mesh24)]),
        dump(6.5, 2, &[(3, 1, Mesh24)]),
        dump(6.9, 1, &[(3, 3, Mesh24)]),
    ]);
    assert_eq!(
        rate(&looped(
            &first_loops,
            &run,
            Some(node_id(3)),
            window(0.0, 60.0)
        )),
        (0, 2)
    );
    // Now its last, late in the second.
    let last_loops = tables(&[
        dump(5.1, 1, &[(3, 3, Mesh24)]),
        dump(5.5, 2, &[(3, 1, Mesh24)]),
        dump(5.9, 1, &[(3, 2, Mesh24)]),
        dump(6.1, 1, &[(3, 3, Mesh24)]),
        dump(6.5, 2, &[(3, 1, Mesh24)]),
        dump(6.9, 1, &[(3, 2, Mesh24)]),
    ]);
    assert_eq!(
        rate(&looped(
            &last_loops,
            &run,
            Some(node_id(3)),
            window(0.0, 60.0)
        )),
        (1, 2)
    );
}

#[test]
fn a_loop_counts_only_if_both_its_snapshots_are_in_the_window_and_once_per_originator() {
    let lasting = towards_3(6.1, &[(1, 2), (2, 4), (4, 1), (5, 3)]);
    let tables = tables(&[a_loop_in_second_5(), lasting]);
    let run = nodes(&[1, 2, 3, 4, 5]);
    // Every second with dumps, each originator: 2 seconds × 5.
    assert_eq!(
        rate(&looped(&tables, &run, None, window(0.0, 60.0))),
        (1, 10)
    );
    assert_eq!(
        rate(&looped(&tables, &run, Some(node_id(3)), window(6.0, 60.0))),
        (0, 1),
        "second 5 is before the window"
    );
    assert_eq!(
        rate(&looped(&tables, &run, Some(node_id(1)), window(0.0, 60.0))),
        (0, 2),
        "towards node 1, no node has a route"
    );
}

#[test]
fn a_switch_is_at_its_events_start_and_a_loop_at_its_seconds() {
    let tables = tables(&[
        dump(9.5, 1, &[(3, 3, Mesh5)]),
        dump(10.5, 1, &[(3, 2, Mesh5)]),
        dump(10.5, 2, &[(3, 1, Mesh5)]),
        dump(11.5, 1, &[(3, 2, Mesh5)]),
        dump(11.5, 2, &[(3, 1, Mesh5)]),
    ]);
    let cut = [event(10.0, EventKind::LinkCut, link(1, 3), None)];
    assert_eq!(
        super::route_switch(
            &tables,
            &cut,
            SwitchCause::LinkCut,
            EVERY_ROUTE,
            window(0.0, 60.0)
        ),
        [(secs(10.0), 0.5)]
    );
    let run = nodes(&[1, 2, 3]);
    assert_eq!(
        looped(&tables, &run, Some(node_id(3)), window(0.0, 60.0)),
        YesNo(vec![
            (secs(9.0), false),
            (secs(10.0), false),
            (secs(11.0), true)
        ]),
        "each second's start, the loop counted at its second snapshot's"
    );
}
