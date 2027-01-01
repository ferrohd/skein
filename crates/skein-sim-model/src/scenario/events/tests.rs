// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of events: the state tables over every pair, and timelines in scenario texts.

use std::collections::BTreeMap;
use std::fmt::Debug;

use proptest::prelude::*;
use rstest::rstest;
use skein_common::radio::Mounting;
use skein_common::testing::node_id;

use super::check::{Capabilities, EventProblem, Sorted, check_timeline, link_bands};
use super::state::{LinkState, Power, Uplink};
use super::*;
use crate::scenario::model::EudLink;
use crate::scenario::raw::events::RawEvent;
use crate::scenario::tests::{errors, errors_by_table, parse, with_tables};
use crate::testing::static_node;

/// What `state` becomes after `change` by `table`'s one row for the pair; a missing or a second row
/// fails.
fn row<S, C>(table: &[(S, C, Option<S>)], state: S, change: C) -> Option<S>
where
    S: Copy + PartialEq + Debug,
    C: Copy + PartialEq + Debug,
{
    let mut rows = table.iter().filter(|(s, c, _)| *s == state && *c == change);
    let (_, _, after) = rows
        .next()
        .unwrap_or_else(|| panic!("no row for {state:?}, {change:?}"));
    assert!(rows.next().is_none(), "one row for {state:?}, {change:?}");
    *after
}

/// Asserts that `table` is whole and that `after` follows it, from the table alone: with the
/// states and the changes its rows name, it has one row per pair (`states × changes` rows, and
/// exactly one for each pair) and `after` gives each row's state. The `#[values]` test of the table
/// is a test per pair on top: its lists can only leave out a test of a pair, never a row.
fn assert_every_pair<S, C>(table: &[(S, C, Option<S>)], after: impl Fn(S, C) -> Option<S>)
where
    S: Copy + PartialEq + Debug,
    C: Copy + PartialEq + Debug,
{
    let (mut states, mut changes) = (Vec::new(), Vec::new());
    for &(state, change, _) in table {
        if !states.contains(&state) {
            states.push(state);
        }
        if !changes.contains(&change) {
            changes.push(change);
        }
    }
    assert_eq!(
        table.len(),
        states
            .len()
            .checked_mul(changes.len())
            .expect("a small table"),
        "one row per pair"
    );
    for &state in &states {
        for &change in &changes {
            row(table, state, change);
        }
    }
    for &(state, change, expected) in table {
        assert_eq!(after(state, change), expected, "{state:?} after {change:?}");
    }
}

/// A node's power after each change, `None` where the change is refused.
fn power_table() -> Vec<(Power, PowerChange, Option<Power>)> {
    use Power::{Crashed, Down, Running};
    use PowerChange as C;
    vec![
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
    ]
}

#[rstest]
fn a_node_goes_down_crashes_or_reboots_only_while_running_and_comes_up_only_after(
    #[values(Power::Running, Power::Down, Power::Crashed)] state: Power,
    #[values(
        PowerChange::Down,
        PowerChange::Up,
        PowerChange::Crash,
        PowerChange::Reboot
    )]
    change: PowerChange,
) {
    assert_eq!(state.after(change), row(&power_table(), state, change));
}

#[test]
fn the_power_table_has_a_row_per_pair() {
    assert_every_pair(&power_table(), Power::after);
}

/// A gateway's uplink after each change, `None` where the change is refused.
fn uplink_table() -> Vec<(Uplink, UplinkChange, Option<Uplink>)> {
    use Uplink::{Down, Unreachable, Up};
    use UplinkChange as C;
    vec![
        (Up, C::Down, Some(Down)),
        (Up, C::Up, None),
        (Up, C::Unreachable, Some(Unreachable)),
        (Down, C::Down, None),
        (Down, C::Up, Some(Up)),
        (Down, C::Unreachable, None),
        (Unreachable, C::Down, Some(Down)),
        (Unreachable, C::Up, Some(Up)),
        (Unreachable, C::Unreachable, None),
    ]
}

#[rstest]
fn an_uplink_goes_down_from_anything_else_becomes_unreachable_only_while_up_and_comes_back(
    #[values(Uplink::Up, Uplink::Down, Uplink::Unreachable)] state: Uplink,
    #[values(UplinkChange::Down, UplinkChange::Up, UplinkChange::Unreachable)] change: UplinkChange,
) {
    assert_eq!(state.after(change), row(&uplink_table(), state, change));
}

#[test]
fn the_uplink_table_has_a_row_per_pair() {
    assert_every_pair(&uplink_table(), Uplink::after);
}

/// An EUD's link after each change, `None` where the change is refused.
fn eud_table() -> Vec<(EudLink, EudChange, Option<EudLink>)> {
    use EudLink::{Attached, Detached};
    vec![
        (Attached, EudChange::Attach, None),
        (Attached, EudChange::Detach, Some(Detached)),
        (Detached, EudChange::Attach, Some(Attached)),
        (Detached, EudChange::Detach, None),
    ]
}

#[rstest]
fn an_eud_is_attached_only_when_detached_and_the_reverse(
    #[values(EudLink::Attached, EudLink::Detached)] state: EudLink,
    #[values(EudChange::Attach, EudChange::Detach)] change: EudChange,
) {
    assert_eq!(state.after(change), row(&eud_table(), state, change));
}

#[test]
fn the_eud_table_has_a_row_per_pair() {
    assert_every_pair(&eud_table(), EudLink::after);
}

/// A degradation by 6 dB.
fn degrade_by_6_db() -> LinkChange {
    LinkChange::Degrade(Attenuation::try_from(6.0).expect("above 0 dB"))
}

/// A link's state after each change, `None` where the change is refused (ADR-092 item 3, ADR-204
/// item 5).
fn link_table() -> Vec<(LinkState, LinkChange, Option<LinkState>)> {
    use LinkChange as C;
    use LinkState::{Cut, Degraded, Gray, Normal};
    let degrade = degrade_by_6_db();
    vec![
        (Normal, C::Cut, Some(Cut)),
        (Normal, C::Restore, None),
        (Normal, degrade, Some(Degraded)),
        (Normal, C::Gray, Some(Gray)),
        (Cut, C::Cut, None),
        (Cut, C::Restore, Some(Normal)),
        (Cut, degrade, None),
        (Cut, C::Gray, None),
        (Degraded, C::Cut, Some(Cut)),
        (Degraded, C::Restore, Some(Normal)),
        (Degraded, degrade, Some(Degraded)),
        (Degraded, C::Gray, None),
        (Gray, C::Cut, Some(Cut)),
        (Gray, C::Restore, Some(Normal)),
        (Gray, degrade, None),
        (Gray, C::Gray, None),
    ]
}

#[rstest]
fn a_link_is_cut_degraded_or_gray_as_its_state_allows_and_restored_unless_normal(
    #[values(
        LinkState::Normal,
        LinkState::Cut,
        LinkState::Degraded,
        LinkState::Gray
    )]
    state: LinkState,
    #[values(
        LinkChange::Cut,
        LinkChange::Restore,
        degrade_by_6_db(),
        LinkChange::Gray
    )]
    change: LinkChange,
) {
    assert_eq!(state.after(change), row(&link_table(), state, change));
}

#[test]
fn the_link_table_has_a_row_per_pair() {
    assert_every_pair(&link_table(), LinkState::after);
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

/// A node on the ground.
const GROUND: Option<Mounting> = Some(Mounting::Ground);
/// A node in the air (no mesh5, 05 A4).
const UAS: Option<Mounting> = Some(Mounting::Uas);

/// A link cut refused on mesh5 at `node`.
fn no_mesh5(node: u8) -> Result<OnBands, EventProblem> {
    Err(EventProblem::NoMesh5 {
        action: EventKind::LinkCut,
        node: node_id(node),
    })
}

/// A node of `mounting` without an uplink or an EUD.
const fn capabilities(mounting: Option<Mounting>) -> Capabilities {
    Capabilities {
        uplink: None,
        mounting,
        eud: None,
    }
}

#[rstest]
// Without a band: mesh5 only between ground nodes (ADR-107; 05 A4; A1 without a mounting).
#[case::between_ground_nodes([GROUND, GROUND], None, Ok(OnBands::Both))]
#[case::a_ground_node_and_a_uas_node([GROUND, UAS], None, Ok(OnBands::One(Band::Mesh24)))]
#[case::a_uas_node_and_a_ground_node([UAS, GROUND], None, Ok(OnBands::One(Band::Mesh24)))]
#[case::two_uas_nodes([UAS, UAS], None, Ok(OnBands::One(Band::Mesh24)))]
#[case::a_node_without_a_mounting([None, GROUND], None, Ok(OnBands::One(Band::Mesh24)))]
// The band it names, which both must run; the lower ID's refusal first.
#[case::mesh24_between_uas_nodes([UAS, UAS], Some(Band::Mesh24), Ok(OnBands::One(Band::Mesh24)))]
#[case::mesh5_between_ground_nodes(
    [GROUND, GROUND], Some(Band::Mesh5), Ok(OnBands::One(Band::Mesh5))
)]
#[case::mesh5_to_a_uas_node([GROUND, UAS], Some(Band::Mesh5), no_mesh5(2))]
#[case::mesh5_refused_at_the_lower_id_first([UAS, None], Some(Band::Mesh5), no_mesh5(1))]
fn a_link_event_acts_on_the_band_it_names_or_on_the_bands_both_nodes_run(
    #[case] mountings: [Option<Mounting>; 2],
    #[case] band: Option<Band>,
    #[case] expected: Result<OnBands, EventProblem>,
) {
    let link = Link::new(node_id(2), node_id(1)).expect("two nodes");
    let [low, high] = mountings.map(capabilities);
    let nodes = BTreeMap::from([(node_id(1), low), (node_id(2), high)]);
    assert_eq!(link_bands(link, band, EventKind::LinkCut, &nodes), expected);
}

#[rstest]
#[case::without_a_band(None)]
#[case::on_mesh24(Some(Band::Mesh24))]
#[case::on_mesh5(Some(Band::Mesh5))]
fn a_link_event_to_a_node_that_is_not_one_is_refused_on_any_band(#[case] band: Option<Band>) {
    let only_1 = BTreeMap::from([(node_id(1), capabilities(GROUND))]);
    let to_9 = Link::new(node_id(1), node_id(9)).expect("two nodes");
    assert_eq!(
        link_bands(to_9, band, EventKind::LinkCut, &only_1),
        Err(EventProblem::NotANode(node_id(9)))
    );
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

#[rstest]
// Power.
#[case::down_up_crash_up_reboot_down(
    vec![
        on_node(1.0, "node_down", 3),
        on_node(2.0, "node_up", 3),
        on_node(3.0, "crash", 3),
        on_node(4.0, "node_up", 3),
        on_node(5.0, "reboot", 3),
        on_node(6.0, "node_down", 3),
    ],
    vec![]
)]
#[case::a_running_node_brought_up(vec![on_node(1.0, "node_up", 1)], vec![("power-state", 0)])]
#[case::a_node_down_twice(
    vec![on_node(1.0, "node_down", 1), on_node(2.0, "node_down", 1)], vec![("power-state", 1)]
)]
#[case::a_crashed_node_rebooted(
    vec![on_node(1.0, "crash", 1), on_node(2.0, "reboot", 1)], vec![("power-state", 1)]
)]
#[case::a_refused_event_changes_nothing(
    vec![on_node(1.0, "node_up", 1), on_node(2.0, "node_down", 1)], vec![("power-state", 0)]
)]
#[case::another_nodes_power_is_its_own(
    vec![on_node(1.0, "node_down", 1), on_node(2.0, "node_down", 3)], vec![]
)]
// Time.
#[case::events_at_one_time_in_the_files_order(
    vec![on_node(5.0, "node_down", 1), on_node(5.0, "node_up", 1)], vec![]
)]
#[case::events_at_one_time_against_the_files_order(
    vec![on_node(5.0, "node_up", 1), on_node(5.0, "node_down", 1)], vec![("power-state", 0)]
)]
#[case::events_at_different_times_in_any_order_of_the_file(
    vec![on_node(9.0, "node_up", 1), on_node(5.0, "node_down", 1)], vec![]
)]
#[case::an_event_at_t_0_and_one_just_before_the_end(
    vec![on_node(0.0, "node_down", 1), on_node(59.5, "node_up", 1)], vec![]
)]
#[case::an_event_at_the_end(vec![on_node(60.0, "node_down", 1)], vec![("event-after-the-end", 0)])]
#[case::an_event_after_the_end_never_happens(
    vec![on_node(70.0, "node_down", 1), on_node(30.0, "node_up", 1)],
    vec![("event-after-the-end", 0), ("power-state", 1)]
)]
// Targets.
#[case::a_node_of_a_group_or_of_no_one(vec![on_node(1.0, "crash", 9)], vec![("not-a-node", 0)])]
#[case::radar_on_running_ground_nodes(
    vec![on_node(1.0, "radar", 1), on_node(2.0, "radar", 3)], vec![]
)]
#[case::radar_on_a_uas_node(vec![on_node(1.0, "radar", 2)], vec![("no-mesh5", 0)])]
#[case::link_events_and_jammers_on_mesh5_at_a_uas_node_from_either_end(
    vec![
        on_link(1.0, "link_cut", [1, 2], Some("mesh5")),
        on_link(2.0, "link_degrade", [2, 3], Some("mesh5")),
        jam(3.0, 2, "mesh5", None),
    ],
    vec![("no-mesh5", 0), ("no-mesh5", 1), ("no-mesh5", 2)]
)]
#[case::link_events_and_jammers_at_a_uas_node_on_mesh24_or_without_a_band(
    vec![
        on_link(1.0, "link_cut", [1, 2], Some("mesh24")),
        on_link(2.0, "link_restore", [2, 1], Some("mesh24")),
        on_link(3.0, "link_degrade", [2, 3], None),
        jam(4.0, 2, "mesh24", None),
        on_link(5.0, "link_cut", [1, 3], Some("mesh5")),
    ],
    vec![]
)]
#[case::radar_on_a_crashed_node(
    vec![on_node(1.0, "crash", 1), on_node(2.0, "radar", 1)], vec![("power-state", 1)]
)]
// Uplink.
#[case::unreachable_down_up_down_up(
    vec![
        on_node(1.0, "uplink_unreachable", 1),
        on_node(2.0, "uplink_down", 1),
        on_node(3.0, "uplink_up", 1),
        on_node(4.0, "uplink_down", 1),
        on_node(5.0, "uplink_up", 1),
    ],
    vec![]
)]
#[case::an_uplink_up_while_up_unreachable_while_down(
    vec![
        on_node(1.0, "uplink_up", 1),
        on_node(2.0, "uplink_down", 1),
        on_node(3.0, "uplink_unreachable", 1),
    ],
    vec![("uplink-state", 0), ("uplink-state", 2)]
)]
#[case::unreachable_twice(
    vec![
        on_node(1.0, "uplink_unreachable", 1),
        on_node(2.0, "uplink_unreachable", 1),
    ],
    vec![("uplink-state", 1)]
)]
#[case::an_uplink_of_a_node_that_is_not_a_gateway(
    vec![on_node(1.0, "uplink_down", 3)], vec![("not-a-gateway", 0)]
)]
// EUD.
#[case::an_eud_attached_at_t_0_detached_a_detached_one_attached(
    vec![
        on_node(1.0, "eud_detach", 1),
        on_node(1.0, "eud_attach", 3),
        on_node(2.0, "eud_attach", 1),
        on_node(2.0, "eud_detach", 3),
    ],
    vec![]
)]
#[case::an_attached_eud_attached(vec![on_node(1.0, "eud_attach", 1)], vec![("eud-state", 0)])]
#[case::a_detached_eud_detached(vec![on_node(1.0, "eud_detach", 3)], vec![("eud-state", 0)])]
#[case::an_eud_event_on_a_node_without_one(
    vec![on_node(1.0, "eud_attach", 2)], vec![("no-eud", 0)]
)]
// Links.
#[case::degrade_degrade_cut_restore_either_end_first(
    vec![
        on_link(1.0, "link_degrade", [1, 2], None),
        on_link(2.0, "link_degrade", [2, 1], Some("mesh24")),
        on_link(3.0, "link_cut", [1, 2], None),
        on_link(4.0, "link_restore", [2, 1], None),
    ],
    vec![]
)]
#[case::a_link_restored_before_it_was_cut(
    vec![on_link(1.0, "link_restore", [1, 2], None)], vec![("link-state", 0)]
)]
#[case::a_cut_link_cut_again_from_its_other_end(
    vec![
        on_link(1.0, "link_cut", [1, 3], None),
        on_link(2.0, "link_cut", [3, 1], Some("mesh5")),
    ],
    vec![("link-state", 1)]
)]
#[case::a_cut_link_degraded(
    vec![
        on_link(1.0, "link_cut", [1, 2], Some("mesh24")),
        on_link(2.0, "link_degrade", [1, 2], Some("mesh24")),
    ],
    vec![("link-state", 1)]
)]
#[case::bands_are_separate(
    vec![
        on_link(1.0, "link_cut", [1, 3], Some("mesh5")),
        on_link(2.0, "link_degrade", [1, 3], Some("mesh24")),
        on_link(3.0, "link_restore", [1, 3], Some("mesh5")),
    ],
    vec![]
)]
#[case::a_refused_link_event_changes_neither_band(
    vec![
        on_link(1.0, "link_cut", [1, 3], Some("mesh5")),
        on_link(2.0, "link_cut", [1, 3], None),
        on_link(3.0, "link_restore", [1, 3], Some("mesh24")),
    ],
    vec![("link-state", 1), ("link-state", 2)]
)]
#[case::without_a_band_a_link_to_a_uas_node_is_restored_on_mesh24_alone_after_a_cut_there(
    vec![
        on_link(1.0, "link_cut", [1, 2], Some("mesh24")),
        on_link(2.0, "link_restore", [1, 2], None),
    ],
    vec![]
)]
#[case::without_a_band_a_link_to_a_uas_node_is_cut_on_mesh24_alone_again_after_a_restore_there(
    vec![
        on_link(1.0, "link_cut", [1, 2], None),
        on_link(2.0, "link_restore", [2, 1], Some("mesh24")),
        on_link(3.0, "link_cut", [1, 2], None),
    ],
    vec![]
)]
#[case::without_a_band_a_link_between_ground_nodes_is_cut_on_both_mesh5_stays_cut(
    vec![
        on_link(1.0, "link_cut", [1, 3], None),
        on_link(2.0, "link_restore", [3, 1], Some("mesh24")),
        on_link(3.0, "link_cut", [1, 3], None),
    ],
    vec![("link-state", 2)]
)]
#[case::links_are_separate(
    vec![
        on_link(1.0, "link_cut", [1, 2], None),
        on_link(2.0, "link_cut", [1, 3], None),
        on_link(3.0, "link_cut", [2, 3], None),
    ],
    vec![]
)]
// A gray link (ADR-204): cut and restored, turned gray again; never on a cut or degraded link, nor
// degraded or gray again; without a band, on both bands of two ground nodes.
#[case::gray_cut_restore_gray_restore(
    vec![
        on_link(1.0, "link_gray", [1, 3], None),
        on_link(2.0, "link_cut", [3, 1], None),
        on_link(3.0, "link_restore", [1, 3], None),
        on_link(4.0, "link_gray", [3, 1], Some("mesh5")),
        on_link(5.0, "link_restore", [1, 3], Some("mesh5")),
    ],
    vec![]
)]
#[case::a_cut_link_turned_gray(
    vec![
        on_link(1.0, "link_cut", [1, 3], Some("mesh24")),
        on_link(2.0, "link_gray", [1, 3], Some("mesh24")),
    ],
    vec![("link-state", 1)]
)]
#[case::a_degraded_link_turned_gray(
    vec![
        on_link(1.0, "link_degrade", [1, 3], None),
        on_link(2.0, "link_gray", [3, 1], None),
    ],
    vec![("link-state", 1)]
)]
#[case::a_gray_link_degraded_or_turned_gray_again(
    vec![
        on_link(1.0, "link_gray", [1, 3], None),
        on_link(2.0, "link_degrade", [1, 3], Some("mesh24")),
        on_link(3.0, "link_gray", [3, 1], Some("mesh5")),
    ],
    vec![("link-state", 1), ("link-state", 2)]
)]
#[case::a_gray_link_on_mesh5_to_a_uas_node(
    vec![on_link(1.0, "link_gray", [1, 2], Some("mesh5"))], vec![("no-mesh5", 0)]
)]
#[case::a_link_from_a_node_to_itself(
    vec![on_link(1.0, "link_cut", [3, 3], None)], vec![("link-to-itself", 0)]
)]
#[case::a_link_to_a_node_of_a_group(
    vec![on_link(1.0, "link_cut", [1, 9], None)], vec![("not-a-node", 0)]
)]
// Jammers.
#[case::a_jam_after_the_last_one_ended_and_on_other_bands_and_nodes(
    vec![
        jam(1.0, 1, "mesh24", Some(10.0)),
        jam(5.0, 1, "mesh5", None),
        jam(5.0, 3, "mesh24", None),
        jam(11.0, 1, "mesh24", Some(1.0)),
    ],
    vec![]
)]
#[case::a_jam_while_one_lasts(
    vec![
        jam(1.0, 1, "mesh24", Some(10.0)),
        jam(10.5, 1, "mesh24", Some(1.0)),
    ],
    vec![("jam-overlap", 1)]
)]
#[case::a_jam_after_one_that_lasts_until_the_end(
    vec![jam(1.0, 1, "mesh5", None), jam(50.0, 1, "mesh5", Some(1.0))], vec![("jam-overlap", 1)]
)]
#[case::a_jam_near_a_node_of_a_group(vec![jam(1.0, 9, "mesh5", None)], vec![("not-a-node", 0)])]
// The parser: an unknown kind, key or value.
#[case::an_unknown_kind(vec![on_node(1.0, "earthquake", 1)], vec![("toml", 0)])]
#[case::a_key_of_another_kind(
    vec![on_node(1.0, "crash", 1) + "band = \"mesh5\"\n"], vec![("toml", 0)]
)]
#[case::a_degradations_strength_under_another_name(
    vec![on_link(1.0, "link_degrade", [1, 2], None) + "snr_db = 10\n"], vec![("toml", 0)]
)]
#[case::a_degradation_without_its_strength(
    vec![on_link(1.0, "link_degrade", [1, 2], None).replace("attenuation_db = 10\n", "")],
    vec![("toml", 0)]
)]
#[case::a_degradation_of_no_loss(
    vec![on_link(1.0, "link_degrade", [1, 2], None).replace("= 10\n", "= 0\n")], vec![("toml", 0)]
)]
#[case::a_cut_with_a_strength(
    vec![on_link(1.0, "link_cut", [1, 2], None) + "attenuation_db = 10\n"], vec![("toml", 0)]
)]
#[case::a_jam_without_its_strength(
    vec![jam(1.0, 1, "mesh24", None).replace("interference_dbm = -81\n", "")], vec![("toml", 0)]
)]
#[case::a_jam_of_no_finite_power(
    vec![jam(1.0, 1, "mesh24", None).replace("= -81\n", "= nan\n")], vec![("toml", 0)]
)]
#[case::an_unknown_band(vec![on_link(1.0, "link_cut", [1, 2], Some("mesh6"))], vec![("toml", 0)])]
#[case::a_link_of_three_nodes(
    vec![on_link(1.0, "link_cut", [1, 2], None).replace("[1, 2]", "[1, 2, 3]")], vec![("toml", 0)]
)]
#[case::a_jam_without_a_band(
    vec![jam(1.0, 1, "mesh5", None).replace("band = \"mesh5\"\n", "")], vec![("toml", 0)]
)]
#[case::a_jam_of_no_time(vec![jam(1.0, 1, "mesh5", Some(0.0))], vec![("toml", 0)])]
#[case::a_negative_time(vec![on_node(-1.0, "crash", 1)], vec![("toml", 0)])]
#[case::an_event_without_a_time(
    vec![on_node(1.0, "crash", 1).replace("at_s = 1.0\n", "")], vec![("toml", 0)]
)]
fn every_impossible_event_is_reported_at_its_table(
    #[case] events: Vec<String>,
    #[case] expected: Vec<(&str, usize)>,
) {
    let (text, lines) = with_tables(&nodes(), &events);
    assert_eq!(errors_by_table(&text, &lines), expected, "{text}");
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
        on_link(7.7, "link_gray", [1, 2], None),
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
            "7.7 s: link_gray 1–2 on mesh24",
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
        EventKind::LinkGray => 13,
        EventKind::JamBand => 14,
    }
}

#[test]
fn every_event_kind_is_read_by_its_name_and_printed_with_it() {
    for (i, &kind) in EventKind::VARIANTS.iter().enumerate() {
        assert_eq!(event_kind_index(kind), i, "EventKind::VARIANTS order");
    }
    skein_common::testing::assert_text_forms::<EventKind>(&[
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
        "link_gray",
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
            EventKind::LinkCut | EventKind::LinkRestore | EventKind::LinkGray => {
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
            | Action::Jam { .. } => panic!("only radar here"),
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
