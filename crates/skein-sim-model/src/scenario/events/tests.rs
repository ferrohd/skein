// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of events: the state tables over every pair, and timelines in scenario texts.

use std::collections::BTreeMap;
use std::fmt::Debug;

use proptest::prelude::*;
use skein_common::regulatory::Mounting;
use skein_common::testing::node_id;

use super::check::{Capabilities, EventProblem, Sorted, check_timeline, link_bands};
use super::state::{LinkState, Power, Uplink};
use super::*;
use crate::scenario::model::EudLink;
use crate::scenario::raw::events::RawEvent;
use crate::scenario::tests::{errors, errors_by_table, parse, with_tables};
use crate::testing::static_node;

/// Asserts `after` against `table` for every (state, change) pair, each pair in one row.
fn assert_every_pair<S, C>(
    states: &[S],
    changes: &[C],
    table: &[(S, C, Option<S>)],
    after: impl Fn(S, C) -> Option<S>,
) where
    S: Copy + PartialEq + Debug,
    C: Copy + PartialEq + Debug,
{
    assert_eq!(
        table.len(),
        states
            .len()
            .checked_mul(changes.len())
            .expect("a small table"),
        "one row per pair"
    );
    for &state in states {
        for &change in changes {
            let row = table
                .iter()
                .find(|(s, c, _)| *s == state && *c == change)
                .unwrap_or_else(|| panic!("no row for {state:?}, {change:?}"));
            assert_eq!(after(state, change), row.2, "{state:?} after {change:?}");
        }
    }
}

#[test]
fn a_node_goes_down_crashes_or_reboots_only_while_running_and_comes_up_only_after() {
    use Power::{Crashed, Down, Running};
    use PowerChange as C;
    assert_every_pair(
        &[Running, Down, Crashed],
        &[C::Down, C::Up, C::Crash, C::Reboot],
        &[
            (Running, C::Down, Some(Down)),
            (Running, C::Up, None),
            (Running, C::Crash, Some(Crashed)),
            (Running, C::Reboot, Some(Running)),
            (Down, C::Down, None),
            (Down, C::Up, Some(Running)),
            (Down, C::Crash, None),
            (Down, C::Reboot, None),
            (Crashed, C::Down, None),
            (Crashed, C::Up, Some(Running)),
            (Crashed, C::Crash, None),
            (Crashed, C::Reboot, None),
        ],
        Power::after,
    );
}

#[test]
fn an_uplink_goes_down_from_anything_else_becomes_unreachable_only_while_up_and_comes_back() {
    use Uplink::{Down, Unreachable, Up};
    use UplinkChange as C;
    assert_every_pair(
        &[Up, Down, Unreachable],
        &[C::Down, C::Up, C::Unreachable],
        &[
            (Up, C::Down, Some(Down)),
            (Up, C::Up, None),
            (Up, C::Unreachable, Some(Unreachable)),
            (Down, C::Down, None),
            (Down, C::Up, Some(Up)),
            (Down, C::Unreachable, None),
            (Unreachable, C::Down, Some(Down)),
            (Unreachable, C::Up, Some(Up)),
            (Unreachable, C::Unreachable, None),
        ],
        Uplink::after,
    );
}

#[test]
fn an_eud_is_attached_only_when_detached_and_the_reverse() {
    use EudLink::{Attached, Detached};
    assert_every_pair(
        &[Attached, Detached],
        &[EudChange::Attach, EudChange::Detach],
        &[
            (Attached, EudChange::Attach, None),
            (Attached, EudChange::Detach, Some(Detached)),
            (Detached, EudChange::Attach, Some(Attached)),
            (Detached, EudChange::Detach, None),
        ],
        EudLink::after,
    );
}

#[test]
fn a_link_is_cut_or_degraded_unless_cut_and_restored_unless_normal() {
    use LinkChange as C;
    use LinkState::{Cut, Degraded, Normal};
    let degrade = C::Degrade(Attenuation::try_from(6.0).expect("above 0 dB"));
    assert_every_pair(
        &[Normal, Cut, Degraded],
        &[C::Cut, C::Restore, degrade],
        &[
            (Normal, C::Cut, Some(Cut)),
            (Normal, C::Restore, None),
            (Normal, degrade, Some(Degraded)),
            (Cut, C::Cut, None),
            (Cut, C::Restore, Some(Normal)),
            (Cut, degrade, None),
            (Degraded, C::Cut, Some(Cut)),
            (Degraded, C::Restore, Some(Normal)),
            (Degraded, degrade, Some(Degraded)),
        ],
        LinkState::after,
    );
}

#[test]
fn on_both_bands_is_on_mesh24_and_mesh5_and_on_one_band_is_on_it() {
    assert_eq!(
        OnBands::Both.bands().collect::<Vec<_>>(),
        [Band::Mesh24, Band::Mesh5]
    );
    for &band in Band::VARIANTS {
        assert_eq!(OnBands::One(band).bands().collect::<Vec<_>>(), [band]);
    }
}

#[test]
fn a_link_event_acts_on_the_band_it_names_or_on_the_bands_both_nodes_run() {
    let (ground, uas) = (Some(Mounting::Ground), Some(Mounting::Uas));
    let (m24, m5) = (Some(Band::Mesh24), Some(Band::Mesh5));
    let on = |band| Ok(OnBands::One(band));
    let no_mesh5 = |node: u8| {
        Err(EventProblem::NoMesh5 {
            action: EventKind::LinkCut,
            node: node_id(node),
        })
    };
    let capabilities = |mounting| Capabilities {
        uplink: None,
        mounting,
        eud: None,
    };
    let link = Link::new(node_id(2), node_id(1)).expect("two nodes");
    for (mountings, band, expected) in [
        // Without a band: mesh5 only between ground nodes (ADR-107; 05 A4; A1 without a mounting).
        ([ground, ground], None, Ok(OnBands::Both)),
        ([ground, uas], None, on(Band::Mesh24)),
        ([uas, ground], None, on(Band::Mesh24)),
        ([uas, uas], None, on(Band::Mesh24)),
        ([None, ground], None, on(Band::Mesh24)),
        // The band it names, which both must run; the lower ID's refusal first.
        ([uas, uas], m24, on(Band::Mesh24)),
        ([ground, ground], m5, on(Band::Mesh5)),
        ([ground, uas], m5, no_mesh5(2)),
        ([uas, None], m5, no_mesh5(1)),
    ] {
        let [low, high] = mountings.map(capabilities);
        let nodes = BTreeMap::from([(node_id(1), low), (node_id(2), high)]);
        assert_eq!(
            link_bands(link, band, EventKind::LinkCut, &nodes),
            expected,
            "{mountings:?}, {band:?}"
        );
    }
    let only_1 = BTreeMap::from([(node_id(1), capabilities(ground))]);
    let to_9 = Link::new(node_id(1), node_id(9)).expect("two nodes");
    for band in [None, m24, m5] {
        assert_eq!(
            link_bands(to_9, band, EventKind::LinkCut, &only_1),
            Err(EventProblem::NotANode(node_id(9))),
            "{band:?}"
        );
    }
}

/// Three `[[nodes]]` for a run of 60 s:
/// - 1: a ground gateway with an attached EUD;
/// - 2: a uas node without an EUD;
/// - 3: a ground node with a detached EUD.
fn nodes() -> String {
    format!(
        "[settings]\nnode.mounting = \"ground\"\n\
         {}eud = {{ attached = true }}\n[nodes.settings]\ngateway.uplink_enabled = true\n\
         {}[nodes.settings]\nnode.mounting = \"uas\"\n\
         {}eud = {{ attached = false }}\n",
        static_node(1, 0.0),
        static_node(2, 100.0),
        static_node(3, 200.0),
    )
}

fn on_node(at: f64, kind: &str, node: u8) -> String {
    format!("[[events]]\nat_s = {at:?}\nkind = \"{kind}\"\nnode = {node}\n")
}

/// A link event; a degradation by 10 dB.
fn on_link(at: f64, kind: &str, [a, b]: [u8; 2], band: Option<&str>) -> String {
    let band = band.map_or_else(String::new, |band| format!("band = \"{band}\"\n"));
    let strength = if kind == "link_degrade" {
        "attenuation_db = 10\n"
    } else {
        ""
    };
    format!("[[events]]\nat_s = {at:?}\nkind = \"{kind}\"\nnodes = [{a}, {b}]\n{band}{strength}")
}

/// A jammer at −81 dBm.
fn jam(at: f64, node: u8, band: &str, duration: Option<f64>) -> String {
    let duration = duration.map_or_else(String::new, |d| format!("duration_s = {d:?}\n"));
    format!(
        "[[events]]\nat_s = {at:?}\nkind = \"jam_band\"\nnode = {node}\nband = \"{band}\"\n\
         interference_dbm = -81\n{duration}"
    )
}

/// A table row: case, events, and the expected problems as (label, index of the event).
type Case = (&'static str, Vec<String>, Vec<(&'static str, usize)>);

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one table with a row per way for a timeline to be possible or not"
)]
fn every_impossible_event_is_reported_at_its_table() {
    let cases: Vec<Case> = vec![
        // Power.
        (
            "down, up, crash, up, reboot, down",
            vec![
                on_node(1.0, "node_down", 3),
                on_node(2.0, "node_up", 3),
                on_node(3.0, "crash", 3),
                on_node(4.0, "node_up", 3),
                on_node(5.0, "reboot", 3),
                on_node(6.0, "node_down", 3),
            ],
            vec![],
        ),
        (
            "a running node brought up",
            vec![on_node(1.0, "node_up", 1)],
            vec![("power-state", 0)],
        ),
        (
            "a node down twice",
            vec![on_node(1.0, "node_down", 1), on_node(2.0, "node_down", 1)],
            vec![("power-state", 1)],
        ),
        (
            "a crashed node rebooted",
            vec![on_node(1.0, "crash", 1), on_node(2.0, "reboot", 1)],
            vec![("power-state", 1)],
        ),
        (
            "a refused event changes nothing",
            vec![on_node(1.0, "node_up", 1), on_node(2.0, "node_down", 1)],
            vec![("power-state", 0)],
        ),
        (
            "another node's power is its own",
            vec![on_node(1.0, "node_down", 1), on_node(2.0, "node_down", 3)],
            vec![],
        ),
        // Time.
        (
            "events at one time in the file's order",
            vec![on_node(5.0, "node_down", 1), on_node(5.0, "node_up", 1)],
            vec![],
        ),
        (
            "events at one time against the file's order",
            vec![on_node(5.0, "node_up", 1), on_node(5.0, "node_down", 1)],
            vec![("power-state", 0)],
        ),
        (
            "events at different times in any order of the file",
            vec![on_node(9.0, "node_up", 1), on_node(5.0, "node_down", 1)],
            vec![],
        ),
        (
            "an event at t = 0 and one just before the end",
            vec![on_node(0.0, "node_down", 1), on_node(59.5, "node_up", 1)],
            vec![],
        ),
        (
            "an event at the end",
            vec![on_node(60.0, "node_down", 1)],
            vec![("event-after-the-end", 0)],
        ),
        (
            "an event after the end never happens",
            vec![on_node(70.0, "node_down", 1), on_node(30.0, "node_up", 1)],
            vec![("event-after-the-end", 0), ("power-state", 1)],
        ),
        // Targets.
        (
            "a node of a group or of no one",
            vec![on_node(1.0, "crash", 9)],
            vec![("not-a-node", 0)],
        ),
        (
            "radar on running ground nodes",
            vec![on_node(1.0, "radar", 1), on_node(2.0, "radar", 3)],
            vec![],
        ),
        (
            "radar on a uas node",
            vec![on_node(1.0, "radar", 2)],
            vec![("no-mesh5", 0)],
        ),
        (
            "link events and jammers on mesh5 at a uas node, from either end",
            vec![
                on_link(1.0, "link_cut", [1, 2], Some("mesh5")),
                on_link(2.0, "link_degrade", [2, 3], Some("mesh5")),
                jam(3.0, 2, "mesh5", None),
            ],
            vec![("no-mesh5", 0), ("no-mesh5", 1), ("no-mesh5", 2)],
        ),
        (
            "link events and jammers at a uas node on mesh24 or without a band",
            vec![
                on_link(1.0, "link_cut", [1, 2], Some("mesh24")),
                on_link(2.0, "link_restore", [2, 1], Some("mesh24")),
                on_link(3.0, "link_degrade", [2, 3], None),
                jam(4.0, 2, "mesh24", None),
                on_link(5.0, "link_cut", [1, 3], Some("mesh5")),
            ],
            vec![],
        ),
        (
            "radar on a crashed node",
            vec![on_node(1.0, "crash", 1), on_node(2.0, "radar", 1)],
            vec![("power-state", 1)],
        ),
        // Uplink.
        (
            "unreachable, down, up, down, up",
            vec![
                on_node(1.0, "uplink_unreachable", 1),
                on_node(2.0, "uplink_down", 1),
                on_node(3.0, "uplink_up", 1),
                on_node(4.0, "uplink_down", 1),
                on_node(5.0, "uplink_up", 1),
            ],
            vec![],
        ),
        (
            "an uplink up while up, unreachable while down",
            vec![
                on_node(1.0, "uplink_up", 1),
                on_node(2.0, "uplink_down", 1),
                on_node(3.0, "uplink_unreachable", 1),
            ],
            vec![("uplink-state", 0), ("uplink-state", 2)],
        ),
        (
            "unreachable twice",
            vec![
                on_node(1.0, "uplink_unreachable", 1),
                on_node(2.0, "uplink_unreachable", 1),
            ],
            vec![("uplink-state", 1)],
        ),
        (
            "an uplink of a node that is not a gateway",
            vec![on_node(1.0, "uplink_down", 3)],
            vec![("not-a-gateway", 0)],
        ),
        // EUD.
        (
            "an EUD attached at t = 0 detached, a detached one attached",
            vec![
                on_node(1.0, "eud_detach", 1),
                on_node(1.0, "eud_attach", 3),
                on_node(2.0, "eud_attach", 1),
                on_node(2.0, "eud_detach", 3),
            ],
            vec![],
        ),
        (
            "an attached EUD attached",
            vec![on_node(1.0, "eud_attach", 1)],
            vec![("eud-state", 0)],
        ),
        (
            "a detached EUD detached",
            vec![on_node(1.0, "eud_detach", 3)],
            vec![("eud-state", 0)],
        ),
        (
            "an EUD event on a node without one",
            vec![on_node(1.0, "eud_attach", 2)],
            vec![("no-eud", 0)],
        ),
        // Links.
        (
            "degrade, degrade, cut, restore, either end first",
            vec![
                on_link(1.0, "link_degrade", [1, 2], None),
                on_link(2.0, "link_degrade", [2, 1], Some("mesh24")),
                on_link(3.0, "link_cut", [1, 2], None),
                on_link(4.0, "link_restore", [2, 1], None),
            ],
            vec![],
        ),
        (
            "a link restored before it was cut",
            vec![on_link(1.0, "link_restore", [1, 2], None)],
            vec![("link-state", 0)],
        ),
        (
            "a cut link cut again from its other end",
            vec![
                on_link(1.0, "link_cut", [1, 3], None),
                on_link(2.0, "link_cut", [3, 1], Some("mesh5")),
            ],
            vec![("link-state", 1)],
        ),
        (
            "a cut link degraded",
            vec![
                on_link(1.0, "link_cut", [1, 2], Some("mesh24")),
                on_link(2.0, "link_degrade", [1, 2], Some("mesh24")),
            ],
            vec![("link-state", 1)],
        ),
        (
            "bands are separate",
            vec![
                on_link(1.0, "link_cut", [1, 3], Some("mesh5")),
                on_link(2.0, "link_degrade", [1, 3], Some("mesh24")),
                on_link(3.0, "link_restore", [1, 3], Some("mesh5")),
            ],
            vec![],
        ),
        (
            "a refused link event changes neither band",
            vec![
                on_link(1.0, "link_cut", [1, 3], Some("mesh5")),
                on_link(2.0, "link_cut", [1, 3], None),
                on_link(3.0, "link_restore", [1, 3], Some("mesh24")),
            ],
            vec![("link-state", 1), ("link-state", 2)],
        ),
        (
            "without a band, a link to a uas node is restored on mesh24 alone after a cut there",
            vec![
                on_link(1.0, "link_cut", [1, 2], Some("mesh24")),
                on_link(2.0, "link_restore", [1, 2], None),
            ],
            vec![],
        ),
        (
            "without a band, a link to a uas node is cut on mesh24 alone, again after a restore there",
            vec![
                on_link(1.0, "link_cut", [1, 2], None),
                on_link(2.0, "link_restore", [2, 1], Some("mesh24")),
                on_link(3.0, "link_cut", [1, 2], None),
            ],
            vec![],
        ),
        (
            "without a band, a link between ground nodes is cut on both: mesh5 stays cut",
            vec![
                on_link(1.0, "link_cut", [1, 3], None),
                on_link(2.0, "link_restore", [3, 1], Some("mesh24")),
                on_link(3.0, "link_cut", [1, 3], None),
            ],
            vec![("link-state", 2)],
        ),
        (
            "links are separate",
            vec![
                on_link(1.0, "link_cut", [1, 2], None),
                on_link(2.0, "link_cut", [1, 3], None),
                on_link(3.0, "link_cut", [2, 3], None),
            ],
            vec![],
        ),
        (
            "a link from a node to itself",
            vec![on_link(1.0, "link_cut", [3, 3], None)],
            vec![("link-to-itself", 0)],
        ),
        (
            "a link to a node of a group",
            vec![on_link(1.0, "link_cut", [1, 9], None)],
            vec![("not-a-node", 0)],
        ),
        // Jammers.
        (
            "a jam after the last one ended, and on other bands and nodes",
            vec![
                jam(1.0, 1, "mesh24", Some(10.0)),
                jam(5.0, 1, "mesh5", None),
                jam(5.0, 3, "mesh24", None),
                jam(11.0, 1, "mesh24", Some(1.0)),
            ],
            vec![],
        ),
        (
            "a jam while one lasts",
            vec![
                jam(1.0, 1, "mesh24", Some(10.0)),
                jam(10.5, 1, "mesh24", Some(1.0)),
            ],
            vec![("jam-overlap", 1)],
        ),
        (
            "a jam after one that lasts until the end",
            vec![jam(1.0, 1, "mesh5", None), jam(50.0, 1, "mesh5", Some(1.0))],
            vec![("jam-overlap", 1)],
        ),
        (
            "a jam near a node of a group",
            vec![jam(1.0, 9, "mesh5", None)],
            vec![("not-a-node", 0)],
        ),
        // The parser: an unknown kind, key or value.
        (
            "an unknown kind",
            vec![on_node(1.0, "earthquake", 1)],
            vec![("toml", 0)],
        ),
        (
            "a key of another kind",
            vec![on_node(1.0, "crash", 1) + "band = \"mesh5\"\n"],
            vec![("toml", 0)],
        ),
        (
            "a degradation's strength under another name",
            vec![on_link(1.0, "link_degrade", [1, 2], None) + "snr_db = 10\n"],
            vec![("toml", 0)],
        ),
        (
            "a degradation without its strength",
            vec![on_link(1.0, "link_degrade", [1, 2], None).replace("attenuation_db = 10\n", "")],
            vec![("toml", 0)],
        ),
        (
            "a degradation of no loss",
            vec![on_link(1.0, "link_degrade", [1, 2], None).replace("= 10\n", "= 0\n")],
            vec![("toml", 0)],
        ),
        (
            "a cut with a strength",
            vec![on_link(1.0, "link_cut", [1, 2], None) + "attenuation_db = 10\n"],
            vec![("toml", 0)],
        ),
        (
            "a jam without its strength",
            vec![jam(1.0, 1, "mesh24", None).replace("interference_dbm = -81\n", "")],
            vec![("toml", 0)],
        ),
        (
            "a jam of no finite power",
            vec![jam(1.0, 1, "mesh24", None).replace("= -81\n", "= nan\n")],
            vec![("toml", 0)],
        ),
        (
            "an unknown band",
            vec![on_link(1.0, "link_cut", [1, 2], Some("mesh6"))],
            vec![("toml", 0)],
        ),
        (
            "a link of three nodes",
            vec![on_link(1.0, "link_cut", [1, 2], None).replace("[1, 2]", "[1, 2, 3]")],
            vec![("toml", 0)],
        ),
        (
            "a jam without a band",
            vec![jam(1.0, 1, "mesh5", None).replace("band = \"mesh5\"\n", "")],
            vec![("toml", 0)],
        ),
        (
            "a jam of no time",
            vec![jam(1.0, 1, "mesh5", Some(0.0))],
            vec![("toml", 0)],
        ),
        (
            "a negative time",
            vec![on_node(-1.0, "crash", 1)],
            vec![("toml", 0)],
        ),
        (
            "an event without a time",
            vec![on_node(1.0, "crash", 1).replace("at_s = 1.0\n", "")],
            vec![("toml", 0)],
        ),
    ];
    let base = nodes();
    for (case, events, expected) in cases {
        let (text, lines) = with_tables(&base, &events);
        assert_eq!(errors_by_table(&text, &lines), expected, "{case}:\n{text}");
    }
}

#[test]
fn every_event_kind_reads_into_its_action_in_time_order() {
    let events = [
        on_node(9.0, "node_up", 3),
        on_node(8.0, "node_down", 3),
        on_node(10.0, "crash", 3),
        on_node(11.0, "node_up", 3),
        on_node(12.0, "reboot", 3),
        on_node(1.0, "radar", 1),
        on_node(2.0, "uplink_unreachable", 1),
        on_node(3.0, "uplink_down", 1),
        on_node(4.0, "uplink_up", 1),
        on_node(5.0, "eud_detach", 1),
        on_node(6.0, "eud_attach", 1),
        on_link(7.0, "link_degrade", [3, 1], Some("mesh5")),
        on_link(7.5, "link_cut", [1, 2], None),
        on_link(7.5, "link_restore", [1, 2], None),
        on_link(7.5, "link_cut", [3, 1], None),
        jam(13.0, 2, "mesh24", Some(2.5)),
        jam(13.0, 3, "mesh5", None),
    ];
    let (text, _) = with_tables(&nodes(), &events);
    let scenario = parse(&text).unwrap_or_else(|e| panic!("{e:?}"));
    let shown: Vec<String> = scenario.events().iter().map(ToString::to_string).collect();
    assert_eq!(
        shown,
        [
            "1 s: radar on node 1",
            "2 s: uplink_unreachable on node 1",
            "3 s: uplink_down on node 1",
            "4 s: uplink_up on node 1",
            "5 s: eud_detach on node 1",
            "6 s: eud_attach on node 1",
            "7 s: link_degrade 1–3 on mesh5 by 10 dB",
            // Without a band: the bands both nodes run (ADR-107), mesh24 alone with the uas node 2.
            "7.5 s: link_cut 1–2 on mesh24",
            "7.5 s: link_restore 1–2 on mesh24",
            "7.5 s: link_cut 1–3 on both bands",
            "8 s: node_down on node 3",
            "9 s: node_up on node 3",
            "10 s: crash on node 3",
            "11 s: node_up on node 3",
            "12 s: reboot on node 3",
            "13 s: jam_band on node 2, mesh24, at -81 dBm, for 2.5 s",
            "13 s: jam_band on node 3, mesh5, at -81 dBm, until the end",
        ]
    );
    let run = scenario.default_run();
    assert_eq!(run.events(), scenario.events());
    // Every kind's text form is the name the file used for it.
    let kinds: Vec<String> = scenario
        .events()
        .iter()
        .map(|e| e.action.kind().to_string())
        .collect();
    let mut read: Vec<&str> = events
        .iter()
        .map(|table| {
            table
                .lines()
                .find_map(|line| line.strip_prefix("kind = \""))
                .and_then(|rest| rest.strip_suffix('"'))
                .expect("a kind line")
        })
        .collect();
    let mut kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
    read.sort_unstable();
    kinds.sort_unstable();
    assert_eq!(kinds, read);
}

/// Position of each variant in `VARIANTS`; the exhaustive match stops compiling when one is added.
fn event_kind_index(kind: EventKind) -> usize {
    match kind {
        EventKind::NodeDown => 0,
        EventKind::NodeUp => 1,
        EventKind::Crash => 2,
        EventKind::Reboot => 3,
        EventKind::Radar => 4,
        EventKind::UplinkDown => 5,
        EventKind::UplinkUp => 6,
        EventKind::UplinkUnreachable => 7,
        EventKind::EudAttach => 8,
        EventKind::EudDetach => 9,
        EventKind::LinkCut => 10,
        EventKind::LinkRestore => 11,
        EventKind::LinkDegrade => 12,
        EventKind::JamBand => 13,
    }
}

#[test]
fn every_event_kind_is_read_by_its_name_and_printed_with_it() {
    for (i, &kind) in EventKind::VARIANTS.iter().enumerate() {
        assert_eq!(event_kind_index(kind), i, "EventKind::VARIANTS order");
    }
    skein_common::name::assert_text_forms::<EventKind>(&[
        "node_down",
        "node_up",
        "crash",
        "reboot",
        "radar",
        "uplink_down",
        "uplink_up",
        "uplink_unreachable",
        "eud_attach",
        "eud_detach",
        "link_cut",
        "link_restore",
        "link_degrade",
        "jam_band",
    ]);
    // The parser's names (serde) are the same: each kind's minimal table reads into its kind, on
    // nodes 1 and 2 on the ground.
    let ground = Capabilities {
        uplink: None,
        mounting: Some(Mounting::Ground),
        eud: None,
    };
    let nodes = BTreeMap::from([(node_id(1), ground), (node_id(2), ground)]);
    for &kind in EventKind::VARIANTS {
        let table = match kind {
            EventKind::LinkCut | EventKind::LinkRestore => {
                format!("kind = \"{kind}\"\nat_s = 1\nnodes = [1, 2]\n")
            }
            EventKind::LinkDegrade => {
                format!("kind = \"{kind}\"\nat_s = 1\nnodes = [1, 2]\nattenuation_db = 3\n")
            }
            EventKind::JamBand => format!(
                "kind = \"{kind}\"\nat_s = 1\nnode = 1\nband = \"mesh5\"\ninterference_dbm = -90\n"
            ),
            EventKind::NodeDown
            | EventKind::NodeUp
            | EventKind::Crash
            | EventKind::Reboot
            | EventKind::Radar
            | EventKind::UplinkDown
            | EventKind::UplinkUp
            | EventKind::UplinkUnreachable
            | EventKind::EudAttach
            | EventKind::EudDetach => format!("kind = \"{kind}\"\nat_s = 1\nnode = 1\n"),
        };
        let raw: RawEvent = toml::from_str(&table).unwrap_or_else(|e| panic!("{kind}: {e}"));
        let event = Event::read(raw, &nodes).expect("valid");
        assert_eq!(event.action.kind(), kind);
    }
}

#[test]
fn a_jammer_lasts_more_than_no_time_or_until_the_end() {
    let start = Duration::from_secs(10);
    let length = PositiveSeconds::try_from(2.5).expect("above 0");
    assert_eq!(
        JamLength::For(length).end(start),
        Some(Duration::from_millis(12_500))
    );
    assert_eq!(JamLength::UntilTheEnd.end(start), None);
    assert!(PositiveSeconds::try_from(0.0).is_err());
}

/// A radar on `node` at `at` seconds.
fn radar(at: u64, node: u8) -> Event {
    Event {
        at: Duration::from_secs(at),
        action: Action::Radar {
            node: node_id(node),
        },
    }
}

/// Nodes 1 to 4 on the ground: each runs mesh5, and so takes radar.
fn on_the_ground() -> BTreeMap<NodeId, Capabilities> {
    let ground = Capabilities {
        uplink: None,
        mounting: Some(Mounting::Ground),
        eud: None,
    };
    (1..=4).map(|n| (node_id(n), ground)).collect()
}

#[test]
fn a_timeline_is_in_time_order_and_file_order_within_a_time() {
    let sorted = Sorted::new(vec![
        ("a", radar(5, 1)),
        ("b", radar(1, 2)),
        ("c", radar(5, 3)),
        ("d", radar(0, 4)),
    ]);
    let timeline = check_timeline(sorted, Duration::from_secs(60), &on_the_ground())
        .expect("every radar can happen");
    let nodes: Vec<u8> = timeline
        .iter()
        .map(|e| match e.action {
            Action::Radar { node } => node.get(),
            Action::Power { .. }
            | Action::Uplink { .. }
            | Action::Eud { .. }
            | Action::Link { .. }
            | Action::Jam { .. } => unreachable!("only radar here"),
        })
        .collect();
    assert_eq!(nodes, [4, 2, 1, 3]);
}

#[test]
fn a_timeline_with_a_refused_event_is_never_made_and_its_problems_come_in_time_order() {
    let sorted = Sorted::new(vec![
        ("late", radar(90, 1)),
        ("fine", radar(1, 2)),
        ("unknown", radar(2, 9)),
    ]);
    let Err(problems) = check_timeline(sorted, Duration::from_secs(60), &on_the_ground()) else {
        panic!("a timeline with two refused events");
    };
    let labels: Vec<(&str, &str)> = problems.iter().map(|(i, p)| (*i, p.kind())).collect();
    assert_eq!(
        labels,
        [("unknown", "not-a-node"), ("late", "event-after-the-end")]
    );
}

#[test]
fn a_group_node_is_no_target_even_when_a_run_would_have_it() {
    let text = format!(
        "{}node_count = 5\n{}[[groups]]\ncount = \"rest\"\n\
         placement = {{ kind = \"chain\", start = [0.0, 0.0], spacing_m = 100.0, height_m = 1.5 }}\n\
         [[events]]\nat_s = 1\nkind = \"crash\"\nnode = 2\n",
        crate::scenario::tests::HEAD,
        static_node(1, 0.0)
    );
    assert_eq!(errors(&text), [("not-a-node", Some(11))]);
}

/// Power events on nodes 1–3 at distinct times (deciseconds below the end).
fn power_events() -> impl Strategy<Value = Vec<(u16, u8, &'static str)>> {
    let kinds = prop::sample::select(vec!["node_down", "node_up", "crash", "reboot"]);
    prop::collection::btree_map(0..600_u16, (1..=3_u8, kinds), 0..24).prop_map(|events| {
        events
            .into_iter()
            .map(|(at, (node, kind))| (at, node, kind))
            .collect()
    })
}

proptest! {
    #[test]
    fn the_order_of_the_file_matters_only_among_events_at_one_time(
        (events, shuffled) in power_events()
            .prop_flat_map(|events| (Just(events.clone()), Just(events).prop_shuffle())),
    ) {
        // The times of the refused events: the same whatever the file's order.
        let refused = |events: &[(u16, u8, &str)]| {
            let tables: Vec<String> = events
                .iter()
                .map(|&(at, node, kind)| on_node(f64::from(at) / 10.0, kind, node))
                .collect();
            let (text, lines) = with_tables(&nodes(), &tables);
            let mut times: Vec<u16> = errors_by_table(&text, &lines)
                .into_iter()
                .map(|(label, index)| {
                    assert_eq!(label, "power-state", "{text}");
                    events[index].0
                })
                .collect();
            times.sort_unstable();
            times
        };
        prop_assert_eq!(refused(&events), refused(&shuffled));
    }
}
