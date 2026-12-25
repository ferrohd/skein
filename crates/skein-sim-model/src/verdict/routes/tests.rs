// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the routing metrics on hand-made dumps, worked out by hand.

use skein_common::regulatory::Band::{Mesh5, Mesh24};

use super::*;
use crate::ids::Link;
use crate::scenario::EventKind;

fn id(n: u8) -> NodeId {
    NodeId::new(n).expect("a node ID")
}

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

fn window(start: f64, end: f64) -> Window {
    Window {
        start: secs(start),
        end: secs(end),
    }
}

/// Node `node`'s dump at `t` s: its route to each originator, through a next hop on a band.
fn dump(t: f64, node: u8, routes: &[(u8, u8, Band)]) -> Vec<RouteSample> {
    routes
        .iter()
        .map(|&(originator, next_hop, band)| RouteSample {
            t: secs(t),
            node: id(node),
            originator: id(originator),
            next_hop: id(next_hop),
            band,
        })
        .collect()
}

fn tables(dumps: &[Vec<RouteSample>]) -> Tables {
    Tables::of(&dumps.concat())
}

fn nodes(ids: &[u8]) -> BTreeSet<NodeId> {
    ids.iter().map(|&n| id(n)).collect()
}

/// No samples.
const NONE: [f64; 0] = [];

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
fn rate(samples: &Samples) -> (usize, usize) {
    match samples {
        Samples::Rate(marks) => (marks.iter().filter(|&&(_, yes)| yes).count(), marks.len()),
        Samples::Series(_) | Samples::Values(_) => panic!("a rate: {samples:?}"),
    }
}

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
        formed(Some(id(2)), window(0.0, 60.0)),
        [1.1],
        "node 2 alone"
    );
    assert_eq!(
        formed(Some(id(1)), window(0.0, 2.0)),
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
    PlayedEvent {
        at: secs(at),
        kind,
        on,
        band,
    }
}

fn link(a: u8, b: u8) -> Acted {
    Acted::Link(Link::new(id(a), id(b)).expect("two nodes"))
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
        node: Some(id(3)),
        originator: None,
    };
    assert_eq!(switch(node_3, window(0.0, 60.0)), [f64::INFINITY]);
    let to_2 = Routes {
        node: None,
        originator: Some(id(2)),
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
        event(30.0, EventKind::Crash, Acted::Node(id(2)), None),
        event(33.0, EventKind::Crash, Acted::Node(id(2)), None),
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
        node: Some(id(1)),
        originator: Some(id(3)),
    };
    assert_eq!(changes(node_1_to_3), [1.5]);
    assert_eq!(
        route_changes(&tables, EVERY_ROUTE, window(4.5, 64.5)),
        [0.0, 2.0],
        "two changes in a minute"
    );
}

#[test]
fn a_loop_is_next_hops_that_come_back_to_a_node_before_the_originator() {
    let tables = tables(&[
        // Second 5: 1 and 2 send to 3 through each other.
        dump(5.1, 1, &[(3, 2, Mesh24), (2, 2, Mesh24)]),
        dump(5.2, 2, &[(3, 1, Mesh24), (1, 1, Mesh24)]),
        // Second 6: the loop is gone; node 2's dump is late in its second.
        dump(6.1, 1, &[(3, 2, Mesh24), (2, 2, Mesh24)]),
        dump(6.9, 2, &[(3, 3, Mesh24), (1, 1, Mesh24)]),
        // Second 7: a longer one, 1 → 2 → 4 → 1.
        dump(7.1, 1, &[(3, 2, Mesh24)]),
        dump(7.1, 2, &[(3, 4, Mesh24)]),
        dump(7.1, 4, &[(3, 1, Mesh24)]),
    ]);
    let run = nodes(&[1, 2, 3, 4]);
    // Every second with dumps, each originator: 3 seconds × 4.
    assert_eq!(
        rate(&looped(&tables, &run, None, window(0.0, 60.0))),
        (2, 12)
    );
    assert_eq!(
        rate(&looped(&tables, &run, Some(id(3)), window(0.0, 60.0))),
        (2, 3)
    );
    assert_eq!(
        rate(&looped(&tables, &run, Some(id(3)), window(6.0, 7.0))),
        (0, 1)
    );
    assert_eq!(
        rate(&looped(&tables, &run, Some(id(1)), window(0.0, 60.0))),
        (0, 3),
        "towards node 1, every route reaches it"
    );
}

#[test]
fn a_switch_is_at_its_events_start_and_a_loop_at_its_seconds() {
    let tables = tables(&[
        dump(9.5, 1, &[(3, 3, Mesh5)]),
        dump(10.5, 1, &[(3, 2, Mesh5)]),
        dump(10.5, 2, &[(3, 1, Mesh5)]),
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
        looped(&tables, &run, Some(id(3)), window(0.0, 60.0)),
        Samples::Rate(vec![(secs(9.0), false), (secs(10.0), true)]),
        "each second's start"
    );
}
