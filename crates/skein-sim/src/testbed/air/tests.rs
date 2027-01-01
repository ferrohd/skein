// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the links following the nodes and the events: what changes, and what is left.

use std::collections::{BTreeMap, BTreeSet};

use skein_common::identity::MacAddress;
use skein_common::radio::TxLevel;
use skein_common::testing::{node_id, secs};
use skein_sim_model::link::{LinkPlan, LinkTable};
use skein_sim_model::scenario::{ImageConfig, Run};
use skein_sim_model::testing::static_node;

use super::*;
use crate::testbed::fakes::{run, walker};
use crate::testbed::plan::Plan;
use crate::testbed::wmediumd::WmediumdConfig;

/// The plan of `run`, every radio's card allowing 20 dBm (simhost's regdb on mesh24).
pub(in crate::testbed) fn plan(run: &Run) -> CardedLinkPlan {
    LinkPlan::new(run, &ImageConfig::reference())
        .with_cards(|_, _| Some(TxLevel::from_dbm(20)))
        .expect("every radio's card")
}

/// Every direction the table gives a budget, cuts or gives no finite budget, as wmediumd would hold
/// it.
pub(in crate::testbed) fn expected(
    table: &LinkTable<CardedOutcome>,
) -> BTreeMap<(MacAddress, MacAddress), i32> {
    table
        .rows
        .iter()
        .filter_map(|row| {
            let snr = match row.outcome {
                CardedOutcome::Budget(budget) => budget.snr(),
                CardedOutcome::Cut | CardedOutcome::NotFinite => CUT_SNR,
                CardedOutcome::OtherChannel => return None,
            };
            let ends = (
                Radio::new(row.from, row.band).address(),
                Radio::new(row.to, row.band).address(),
            );
            Some((ends, snr.db()))
        })
        .collect()
}

/// Every direction the table makes gray, as wmediumd would hold them (ADR-204).
pub(in crate::testbed) fn expected_gray(
    table: &LinkTable<CardedOutcome>,
) -> BTreeSet<(MacAddress, MacAddress)> {
    table
        .rows
        .iter()
        .filter(|row| {
            matches!(row.outcome, CardedOutcome::Budget(budget)
                if budget.unicast_data() == UnicastData::Lost)
        })
        .map(|row| {
            (
                Radio::new(row.from, row.band).address(),
                Radio::new(row.to, row.band).address(),
            )
        })
        .collect()
}

/// The SNRs of `updates` into `held`, as wmediumd takes them.
pub(in crate::testbed) fn apply(
    held: &mut BTreeMap<(MacAddress, MacAddress), i32>,
    updates: &[LinkUpdate],
) {
    for update in updates {
        if let LinkUpdate::Snr(update) = update {
            held.insert((update.from, update.to), update.snr.db());
        }
    }
}

/// The gray flags of `updates` into `gray`, the directions wmediumd holds gray.
pub(in crate::testbed) fn apply_gray(
    gray: &mut BTreeSet<(MacAddress, MacAddress)>,
    updates: &[LinkUpdate],
) {
    for update in updates {
        if let LinkUpdate::Gray(update) = update {
            match update.unicast_data {
                UnicastData::Lost => gray.insert((update.from, update.to)),
                UnicastData::Carried => gray.remove(&(update.from, update.to)),
            };
        }
    }
}

/// The SNR updates of a run without a gray link, which sends no gray update.
pub(in crate::testbed) fn snrs(updates: &[LinkUpdate]) -> Vec<SnrUpdate> {
    updates
        .iter()
        .map(|update| match update {
            LinkUpdate::Snr(update) => *update,
            LinkUpdate::Gray(update) => panic!("a gray update without a gray link: {update:?}"),
        })
        .collect()
}

#[test]
fn the_first_changes_set_every_link_and_a_still_run_sends_nothing_more() {
    let run = run(&[
        static_node(1, 0.0),
        static_node(4, 150.0),
        static_node(7, 300.0),
    ]
    .concat());
    let plan = plan(&run);
    let mut links = LinkUpdates::new(plan.clone());
    let first = links.changes_at(Duration::ZERO);
    // Both bands, every ordered pair of three nodes.
    assert_eq!(first.len(), 2 * 3 * 2);
    let mut held = BTreeMap::new();
    apply(&mut held, &first);
    assert_eq!(held, expected(&plan.at(Duration::ZERO)));
    for t in [1, 60, 600] {
        assert_eq!(links.changes_at(Duration::from_secs(t)), [], "{t} s");
    }
}

#[test]
fn a_moving_node_changes_only_its_own_links_and_what_was_sent_is_always_the_table() {
    let run = run(&[static_node(1, 0.0), static_node(4, 150.0), walker(9)].concat());
    let plan = plan(&run);
    let mut links = LinkUpdates::new(plan.clone());
    let mut held = BTreeMap::new();
    apply(&mut held, &links.changes_at(Duration::ZERO));
    let walking = [Band::Mesh24, Band::Mesh5].map(|band| Radio::new(node_id(9), band).address());
    let mut sent = 0;
    for tick in 1..=600_u32 {
        let t = UPDATE_PERIOD * tick;
        let changes = links.changes_at(t);
        for update in &changes {
            let (from, to) = update.direction();
            assert!(
                walking.contains(&from) || walking.contains(&to),
                "{t:?}: {update:?} is not the walker's"
            );
        }
        sent += changes.len();
        apply(&mut held, &changes);
        assert_eq!(held, expected(&plan.at(t)), "{t:?}");
    }
    assert!(sent > 0, "the walker's links changed in a minute");
}

#[test]
fn changes_of_an_earlier_time_are_none_and_the_links_stay_those_of_the_later_one() {
    // The walker moves between 9 and 10 s, and 1–4 is cut at 9.5 s.
    let cut = "[[events]]\nat_s = 9.5\nkind = \"link_cut\"\nnodes = [1, 4]\n";
    let run = run(&[
        static_node(1, 0.0),
        static_node(4, 150.0),
        walker(9),
        cut.to_owned(),
    ]
    .concat());
    let plan = plan(&run);
    assert_ne!(
        expected(&plan.at(secs(9.0))),
        expected(&plan.at(secs(10.0)))
    );
    let mut links = LinkUpdates::new(plan.clone());
    let mut held = BTreeMap::new();
    apply(&mut held, &links.changes_at(Duration::ZERO));
    apply(&mut held, &links.changes_at(secs(10.0)));
    assert_eq!(links.changes_at(secs(9.0)), [], "nothing goes back to 9 s");
    assert_eq!(held, expected(&plan.at(secs(10.0))));
    // A later time goes on from there.
    apply(&mut held, &links.changes_at(secs(11.0)));
    assert_eq!(held, expected(&plan.at(secs(11.0))));
}

#[test]
fn a_band_that_is_down_and_other_channels_are_never_set_as_the_configuration_cuts_them() {
    // Node 2 flies (`uas`: no mesh5); node 3's mesh "b" puts its mesh5 on another channel.
    let run = run(&format!(
        "{}{}[nodes.settings]\nnode.mounting = \"uas\"\n{}[nodes.settings]\nmesh.name = \"b\"\n",
        static_node(1, 0.0),
        static_node(2, 50.0),
        static_node(3, 100.0)
    ));
    let updates = LinkUpdates::new(plan(&run)).changes_at(Duration::ZERO);
    let mesh5 = |n: u8| Radio::new(node_id(n), Band::Mesh5).address();
    for update in &updates {
        let (from, to) = update.direction();
        for node in [2, 3] {
            assert!(from != mesh5(node) && to != mesh5(node), "{update:?}");
        }
    }
    // mesh24 runs on 1+5 everywhere: all six directions; mesh5 none.
    assert_eq!(updates.len(), 6);
}

#[test]
fn a_budget_that_is_no_finite_number_is_cut_whenever_it_is_one() {
    // On mesh24 an exponent near the largest f64: a finite loss within 1 m, an infinite one past it.
    // Node 2 starts 0.5 m from node 1 and walks away; node 3 stands 100 m off.
    let walker = "[[nodes]]\nid = 2\ntrajectory = { kind = \"random_waypoint\", pos = [0.5, 0.0], \
                  height_m = 1.5, area = { min = [0.0, 0.0], max = [400.0, 400.0] }, \
                  speed_kmh = [30.0, 60.0], pause_s = [0.0, 0.0] }\n";
    let bands = "[bands.mesh24]\npathloss_exponent = 1e308\n";
    let run = run(&format!(
        "{}{walker}{}{bands}",
        static_node(1, 0.0),
        static_node(3, 100.0)
    ));
    let plan = plan(&run);
    let (start, later) = (Duration::ZERO, Duration::from_secs(10));
    let outcome = |t: Duration, from: u8, to: u8| {
        let ends = (node_id(from), node_id(to));
        plan.at(t)
            .rows
            .into_iter()
            .find(|row| row.band == Band::Mesh24 && (row.from, row.to) == ends)
            .map(|row| row.outcome)
    };
    assert!(matches!(
        outcome(start, 1, 2),
        Some(CardedOutcome::Budget(_))
    ));
    assert_eq!(outcome(later, 1, 2), Some(CardedOutcome::NotFinite));
    assert_eq!(outcome(start, 1, 3), Some(CardedOutcome::NotFinite));

    let mut links = LinkUpdates::new(plan.clone());
    let mut held = BTreeMap::new();
    let on_mesh24 = |held: &BTreeMap<_, i32>, from, to| {
        held[&(radio(from, Band::Mesh24), radio(to, Band::Mesh24))]
    };
    let first = links.changes_at(start);
    apply(&mut held, &first);
    // Every direction of both bands, those of node 3 on mesh24 cut.
    assert_eq!(first.len(), 2 * 3 * 2);
    for (from, to) in [(1, 3), (3, 1), (2, 3), (3, 2)] {
        assert_eq!(on_mesh24(&held, from, to), CUT_SNR.db(), "{from} → {to}");
    }
    assert_ne!(on_mesh24(&held, 1, 2), CUT_SNR.db());
    // Node 2 walks out of the finite budget: its links on mesh24 are cut, not left as they were.
    apply(&mut held, &links.changes_at(later));
    for (from, to) in [(1, 2), (2, 1)] {
        assert_eq!(on_mesh24(&held, from, to), CUT_SNR.db(), "{from} → {to}");
    }
    assert_eq!(held, expected(&plan.at(later)));
}

#[test]
fn a_card_that_allows_less_lowers_the_snr() {
    let run = run(&[static_node(1, 0.0), static_node(4, 100.0)].concat());
    let snr = |dbm: u8| {
        let plan = LinkPlan::new(&run, &ImageConfig::reference())
            .with_cards(|_, _| Some(TxLevel::from_dbm(dbm)))
            .expect("every radio's card");
        snrs(&LinkUpdates::new(plan).changes_at(Duration::ZERO))[0]
            .snr
            .db()
    };
    // etsi's mesh24: 20 dBm EIRP less 5 dBi, 15 dBm, below a 20-dBm card; a 10-dBm card takes 5 dB.
    assert_eq!(snr(20) - snr(10), 5);
    assert_eq!(snr(20), snr(15));
}

#[test]
fn no_update_sets_a_pair_the_configuration_cuts_so_its_cuts_hold() {
    // Node 2 flies (`uas`: no mesh5), and node 3's mesh "b" puts its mesh5 on another channel.
    let events = "[[events]]\nat_s = 10\nkind = \"link_cut\"\nnodes = [1, 4]\n\
                  [[events]]\nat_s = 20\nkind = \"link_restore\"\nnodes = [1, 4]\n";
    let run = run(&format!(
        "{}{}{}[nodes.settings]\nnode.mounting = \"uas\"\n{}[nodes.settings]\nmesh.name = \"b\"\n{events}",
        static_node(1, 0.0),
        static_node(4, 150.0),
        walker(2),
        static_node(3, 100.0),
    ));
    let config = WmediumdConfig::of(&Plan::of_run(&run, &ImageConfig::reference()));
    let stations: Vec<MacAddress> = config.stations().collect();
    let cut: BTreeSet<(MacAddress, MacAddress)> = config
        .cut_links()
        .map(|(from, to, _)| (stations[from.get()], stations[to.get()]))
        .collect();
    let is_cut = |update: &LinkUpdate| {
        let (from, to) = update.direction();
        cut.contains(&(from, to)) || cut.contains(&(to, from))
    };
    let mut links = LinkUpdates::new(plan(&run));
    let mut sent = 0_usize;
    for tick in 0..=600_u32 {
        match tick {
            50 => links.power_off(node_id(4)),
            150 => links.power_on(node_id(4)),
            _ => {}
        }
        let t = UPDATE_PERIOD * tick;
        for update in links.changes_at(t) {
            assert!(!is_cut(&update), "{t:?}: {update:?}");
            sent = sent.saturating_add(1);
        }
    }
    assert!(sent > 0);
}

/// Node `n`'s radio on `band`.
fn radio(n: u8, band: Band) -> MacAddress {
    Radio::new(node_id(n), band).address()
}

#[test]
fn the_events_cut_degrade_and_jam_the_links_wmediumd_holds() {
    let events = "[[events]]\nat_s = 10\nkind = \"link_degrade\"\nnodes = [1, 4]\n\
                  band = \"mesh24\"\nattenuation_db = 6\n\
                  [[events]]\nat_s = 20\nkind = \"jam_band\"\nnode = 4\nband = \"mesh24\"\n\
                  interference_dbm = -85\nduration_s = 5\n\
                  [[events]]\nat_s = 30\nkind = \"link_cut\"\nnodes = [4, 1]\n\
                  [[events]]\nat_s = 40\nkind = \"link_restore\"\nnodes = [1, 4]\n";
    let run = run(&[
        static_node(1, 0.0),
        static_node(4, 100.0),
        static_node(7, 200.0),
        events.to_owned(),
    ]
    .concat());
    let mut links = LinkUpdates::new(plan(&run));
    let mut held = BTreeMap::new();
    apply(&mut held, &links.changes_at(Duration::ZERO));
    let base = held.clone();
    let (m24, m5) = (Band::Mesh24, Band::Mesh5);
    let changed = |updates: &[LinkUpdate]| -> Vec<(MacAddress, MacAddress)> {
        updates.iter().map(LinkUpdate::direction).collect()
    };
    let drop = |held: &BTreeMap<_, i32>, from, to| base[&(from, to)] - held[&(from, to)];

    // The degradation: both directions of 1–4 on mesh24, by its whole 6 dB.
    let updates = links.changes_at(secs(10.0));
    assert_eq!(
        changed(&updates),
        [
            (radio(1, m24), radio(4, m24)),
            (radio(4, m24), radio(1, m24))
        ]
    );
    apply(&mut held, &updates);
    assert_eq!(drop(&held, radio(1, m24), radio(4, m24)), 6);
    assert_eq!(drop(&held, radio(4, m24), radio(1, m24)), 6);

    // The jammer near node 4 adds 6.97 dB of noise (−91 ⊕ −85 dBm) to the links into it on mesh24.
    let updates = links.changes_at(secs(20.0));
    assert_eq!(
        changed(&updates),
        [
            (radio(1, m24), radio(4, m24)),
            (radio(7, m24), radio(4, m24))
        ]
    );
    apply(&mut held, &updates);
    assert!(
        [6, 7].contains(&drop(&held, radio(7, m24), radio(4, m24))),
        "{held:?}"
    );
    assert!([12, 13].contains(&drop(&held, radio(1, m24), radio(4, m24))));
    assert_eq!(
        drop(&held, radio(4, m24), radio(7, m24)),
        0,
        "out of node 4"
    );
    assert_eq!(links.changes_at(secs(24.0)), []);

    // Its end, after 5 s.
    apply(&mut held, &links.changes_at(secs(25.0)));
    assert_eq!(drop(&held, radio(7, m24), radio(4, m24)), 0);
    assert_eq!(drop(&held, radio(1, m24), radio(4, m24)), 6);

    // The cut: both directions on both bands at the cut's SNR; the restore ends the degradation.
    let updates = links.changes_at(secs(30.0));
    assert_eq!(updates.len(), 4);
    assert!(
        snrs(&updates).iter().all(|u| u.snr == CUT_SNR),
        "{updates:?}"
    );
    apply(&mut held, &updates);
    assert_eq!(held[&(radio(4, m5), radio(1, m5))], -10);
    assert_eq!(links.changes_at(secs(35.0)), []);
    apply(&mut held, &links.changes_at(secs(40.0)));
    assert_eq!(held, base);
}

#[test]
fn an_off_nodes_links_stay_cut_whatever_else_changes_until_it_is_on_again() {
    let events = "[[events]]\nat_s = 10\nkind = \"link_degrade\"\nnodes = [1, 4]\n\
                  band = \"mesh24\"\nattenuation_db = 6\n";
    let run = run(&[
        static_node(1, 0.0),
        static_node(4, 100.0),
        static_node(7, 200.0),
        events.to_owned(),
    ]
    .concat());
    let mut links = LinkUpdates::new(plan(&run));
    let mut held = BTreeMap::new();
    apply(&mut held, &links.changes_at(Duration::ZERO));
    let base = held.clone();
    let node4 = node_id(4);

    // Node 4's links to 1 and 7, both ways, both bands.
    links.power_off(node4);
    let cut = links.changes_at(secs(5.0));
    assert_eq!(cut.len(), 8);
    let four = [radio(4, Band::Mesh24), radio(4, Band::Mesh5)];
    for update in &snrs(&cut) {
        assert!(
            four.contains(&update.from) || four.contains(&update.to),
            "{update:?}"
        );
        assert_eq!(update.snr, CUT_SNR, "{update:?}");
    }
    apply(&mut held, &cut);
    // The degradation of 1–4 changes nothing while node 4 is off.
    assert_eq!(links.changes_at(secs(10.0)), []);
    links.power_off(node4);
    assert_eq!(links.changes_at(secs(11.0)), [], "off twice is off");

    // Back on: what the plan gives then, the degradation included.
    links.power_on(node4);
    let back = links.changes_at(secs(20.0));
    assert_eq!(back.len(), 8);
    apply(&mut held, &back);
    assert_eq!(held, expected(&plan(&run).at(secs(20.0))));
    let m24 = Band::Mesh24;
    assert_eq!(
        base[&(radio(1, m24), radio(4, m24))] - held[&(radio(1, m24), radio(4, m24))],
        6
    );
}

/// The gray flags of `updates`: each direction and what it does with its unicast data.
fn flags(updates: &[LinkUpdate]) -> Vec<((MacAddress, MacAddress), UnicastData)> {
    updates
        .iter()
        .filter_map(|update| match update {
            LinkUpdate::Gray(update) => Some(((update.from, update.to), update.unicast_data)),
            LinkUpdate::Snr(_) => None,
        })
        .collect()
}

/// The four directions of 1–4, both bands, each with `unicast_data`.
fn of_1_4(unicast_data: UnicastData) -> Vec<((MacAddress, MacAddress), UnicastData)> {
    [Band::Mesh24, Band::Mesh5]
        .into_iter()
        .flat_map(|band| {
            [(1, 4), (4, 1)].map(|(a, b)| ((radio(a, band), radio(b, band)), unicast_data))
        })
        .collect()
}

#[test]
fn a_gray_link_sets_its_flag_keeps_its_snr_and_its_cut_or_restore_clears_the_flag() {
    // ADR-204: gray at 10 s, cut at 20 s, restored at 30 s; gray again at 40 s, restored at 50 s.
    let events = "[[events]]\nat_s = 10\nkind = \"link_gray\"\nnodes = [1, 4]\n\
                  [[events]]\nat_s = 20\nkind = \"link_cut\"\nnodes = [4, 1]\n\
                  [[events]]\nat_s = 30\nkind = \"link_restore\"\nnodes = [1, 4]\n\
                  [[events]]\nat_s = 40\nkind = \"link_gray\"\nnodes = [4, 1]\n\
                  [[events]]\nat_s = 50\nkind = \"link_restore\"\nnodes = [1, 4]\n";
    let run = run(&[
        static_node(1, 0.0),
        static_node(4, 100.0),
        static_node(7, 200.0),
        events.to_owned(),
    ]
    .concat());
    let plan = plan(&run);
    let mut links = LinkUpdates::new(plan.clone());
    let (mut held, mut gray) = (BTreeMap::new(), BTreeSet::new());
    let first = links.changes_at(Duration::ZERO);
    assert_eq!(flags(&first), [], "wmediumd starts with no gray direction");
    apply(&mut held, &first);
    let snr = held.clone();
    let mut at = |t: f64| {
        let updates = links.changes_at(secs(t));
        apply(&mut held, &updates);
        apply_gray(&mut gray, &updates);
        assert_eq!(held, expected(&plan.at(secs(t))), "{t} s");
        assert_eq!(gray, expected_gray(&plan.at(secs(t))), "{t} s");
        (updates, held.clone())
    };
    // Gray: the flag alone, both ways, both bands; the SNR as it was.
    let (updates, now) = at(10.0);
    assert_eq!(flags(&updates), of_1_4(UnicastData::Lost));
    assert_eq!(updates.len(), 4, "no SNR changes");
    assert_eq!(now, snr);
    // Cut: every direction's SNR and flag.
    let (updates, _) = at(20.0);
    assert_eq!(flags(&updates), of_1_4(UnicastData::Carried));
    assert_eq!(directions(&updates), 4);
    assert_eq!(updates.len(), 8);
    // Restored: the SNR back, no flag to send.
    let (updates, now) = at(30.0);
    assert_eq!(flags(&updates), []);
    assert_eq!(now, snr);
    // Gray again, then restored: the flag on, then off, the SNR never touched.
    let (updates, _) = at(40.0);
    assert_eq!(flags(&updates), of_1_4(UnicastData::Lost));
    let (updates, now) = at(50.0);
    assert_eq!(flags(&updates), of_1_4(UnicastData::Carried));
    assert_eq!(now, snr);
    assert_eq!(links.changes_at(secs(60.0)), []);
}

#[test]
fn an_off_nodes_gray_links_lose_their_flag_until_it_is_on_again() {
    let events = "[[events]]\nat_s = 10\nkind = \"link_gray\"\nnodes = [1, 4]\n";
    let run = run(&[
        static_node(1, 0.0),
        static_node(4, 100.0),
        static_node(7, 200.0),
        events.to_owned(),
    ]
    .concat());
    let mut links = LinkUpdates::new(plan(&run));
    links.changes_at(Duration::ZERO);
    assert_eq!(
        flags(&links.changes_at(secs(10.0))),
        of_1_4(UnicastData::Lost)
    );
    // Node 4 off: its links cut, the flags of 1–4 cleared with them.
    links.power_off(node_id(4));
    let off = links.changes_at(secs(15.0));
    assert_eq!(flags(&off), of_1_4(UnicastData::Carried));
    assert_eq!(
        directions(&off),
        8,
        "node 4's links to 1 and 7, both ways, both bands"
    );
    // Back on: its links as the plan gives them, 1–4 still gray.
    links.power_on(node_id(4));
    let on = links.changes_at(secs(20.0));
    assert_eq!(flags(&on), of_1_4(UnicastData::Lost));
    assert_eq!(directions(&on), 8);
}

#[test]
fn a_direction_counts_once_whatever_its_updates_set() {
    let (a, b, c) = (
        radio(1, Band::Mesh24),
        radio(4, Band::Mesh24),
        radio(7, Band::Mesh24),
    );
    let snr = |from, to| {
        LinkUpdate::Snr(SnrUpdate {
            from,
            to,
            snr: CUT_SNR,
        })
    };
    let gray = |from, to| {
        LinkUpdate::Gray(GrayUpdate {
            from,
            to,
            unicast_data: UnicastData::Carried,
        })
    };
    assert_eq!(directions(&[]), 0);
    assert_eq!(directions(&[snr(a, b), gray(a, b)]), 1);
    assert_eq!(directions(&[snr(a, b), snr(b, a), gray(a, c)]), 3);
}
