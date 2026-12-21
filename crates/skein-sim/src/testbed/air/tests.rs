// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the links following the nodes: what changes, what is left, and the loop's ticks on a
//! paused clock.

use std::collections::BTreeMap;
use std::io;

use skein_common::identity::MacAddress;
use skein_common::tx_power::TxLevel;

use super::*;
use crate::link::{CardMax, LinkTable};
use crate::scenario::Run;
use crate::testbed::fakes::{image, run};

fn still(id: u8, x: f64) -> String {
    format!(
        "[[nodes]]\nid = {id}\ntrajectory = {{ kind = \"static\", pos = [{x:?}, 0.0], height_m = 1.5 }}\n"
    )
}

fn walker(id: u8) -> String {
    format!(
        "[[nodes]]\nid = {id}\ntrajectory = {{ kind = \"random_waypoint\", pos = [50.0, 0.0], \
         height_m = 1.5, area = {{ min = [0.0, 0.0], max = [400.0, 400.0] }}, \
         speed_kmh = [30.0, 60.0], pause_s = [0.0, 0.0] }}\n"
    )
}

/// The plan of `run`, every radio's card allowing 20 dBm (simhost's regdb on mesh24).
fn plan(run: &Run) -> LinkPlan {
    LinkPlan::new(run, &image()).with_cards(|_, _| CardMax::Reported(TxLevel::from_dbm(20)))
}

/// Every direction the table gives a budget, as wmediumd would hold it.
fn expected(table: &LinkTable) -> BTreeMap<(MacAddress, MacAddress), i32> {
    table
        .rows
        .iter()
        .filter_map(|row| match row.outcome {
            Outcome::Budget(budget) => Some((
                (
                    Radio::new(row.from, row.band).address(),
                    Radio::new(row.to, row.band).address(),
                ),
                budget.snr().db(),
            )),
            Outcome::TxPowerAtRunTime | Outcome::OtherChannel | Outcome::NotFinite => None,
        })
        .collect()
}

fn apply(held: &mut BTreeMap<(MacAddress, MacAddress), i32>, updates: &[SnrUpdate]) {
    for update in updates {
        held.insert((update.from, update.to), update.snr.db());
    }
}

#[test]
fn the_first_changes_set_every_link_and_a_still_run_sends_nothing_more() {
    let run = run(&[still(1, 0.0), still(4, 150.0), still(7, 300.0)].concat());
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
    let run = run(&[still(1, 0.0), still(4, 150.0), walker(9)].concat());
    let plan = plan(&run);
    let mut links = LinkUpdates::new(plan.clone());
    let mut held = BTreeMap::new();
    apply(&mut held, &links.changes_at(Duration::ZERO));
    let walking = [Band::Mesh24, Band::Mesh5]
        .map(|band| Radio::new(NodeId::new(9).expect("ID"), band).address());
    let mut sent = 0;
    for tick in 1..=600_u32 {
        let t = UPDATE_PERIOD * tick;
        let changes = links.changes_at(t);
        for update in &changes {
            assert!(
                walking.contains(&update.from) || walking.contains(&update.to),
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
fn links_without_a_budget_keep_wmediumds_default() {
    // Node 2 flies (`uas`: no mesh5); node 3's mesh "b" puts its mesh5 on another channel.
    let run = run(&format!(
        "{}{}[nodes.settings]\nnode.mounting = \"uas\"\n{}[nodes.settings]\nmesh.name = \"b\"\n",
        still(1, 0.0),
        still(2, 50.0),
        still(3, 100.0)
    ));
    let updates = LinkUpdates::new(plan(&run)).changes_at(Duration::ZERO);
    let mesh5 = |n: u8| Radio::new(NodeId::new(n).expect("ID"), Band::Mesh5).address();
    for update in &updates {
        for node in [2, 3] {
            assert!(
                update.from != mesh5(node) && update.to != mesh5(node),
                "{update:?}"
            );
        }
    }
    // mesh24 runs on 1+5 everywhere: all six directions; mesh5 none.
    assert_eq!(updates.len(), 6);
}

#[test]
fn a_card_that_allows_less_lowers_the_snr() {
    let run = run(&[still(1, 0.0), still(4, 100.0)].concat());
    let snr = |dbm: u8| {
        let plan = LinkPlan::new(&run, &image())
            .with_cards(|_, _| CardMax::Reported(TxLevel::from_dbm(dbm)));
        LinkUpdates::new(plan).changes_at(Duration::ZERO)[0]
            .snr
            .db()
    };
    // etsi's mesh24: 20 dBm EIRP less 5 dBi, 15 dBm, below a 20-dBm card; a 10-dBm card takes 5 dB.
    assert_eq!(snr(20) - snr(10), 5);
    assert_eq!(snr(20), snr(15));
}

/// An air that records each set with the time it came, or refuses every set.
#[derive(Debug, Default)]
struct RecordingAir {
    sets: Vec<(Instant, usize)>,
    refuse: bool,
}

impl Air for RecordingAir {
    fn set(
        &mut self,
        updates: &[SnrUpdate],
    ) -> impl std::future::Future<Output = Result<(), PortError>> + Send {
        let result = if self.refuse {
            Err(PortError::Refused(io::Error::other("refused")))
        } else {
            self.sets.push((Instant::now(), updates.len()));
            Ok(())
        };
        std::future::ready(result)
    }
}

#[tokio::test(start_paused = true)]
async fn the_loop_follows_a_walker_every_tenth_of_a_second_and_stops_at_a_failure() {
    let run = run(&[still(1, 0.0), walker(9)].concat());
    let mut links = LinkUpdates::new(plan(&run));
    links.changes_at(Duration::ZERO);
    let mut air = RecordingAir::default();
    let start = Instant::now();
    tokio::select! {
        result = follow(&mut air, &mut links, start) => panic!("the loop ended: {result:?}"),
        () = tokio::time::sleep(Duration::from_secs(30)) => {}
    }
    assert!(!air.sets.is_empty(), "the walker's links changed in 30 s");
    for &(at, count) in &air.sets {
        let since = at.duration_since(start);
        assert!(count > 0, "only changes are sent");
        assert_eq!(since.as_millis() % 100, 0, "on a tick: {since:?}");
        assert!(since >= UPDATE_PERIOD, "t = 0 was set before the boot");
    }

    let mut refusing = RecordingAir {
        refuse: true,
        ..RecordingAir::default()
    };
    let failed = follow(&mut refusing, &mut links, Instant::now()).await;
    assert!(matches!(failed, Err(PortError::Refused(_))), "{failed:?}");
}

#[tokio::test(start_paused = true)]
async fn a_still_run_sends_nothing_after_t_0() {
    let run = run(&[still(1, 0.0), still(4, 150.0)].concat());
    let mut links = LinkUpdates::new(plan(&run));
    links.changes_at(Duration::ZERO);
    let mut air = RecordingAir::default();
    tokio::select! {
        result = follow(&mut air, &mut links, Instant::now()) => panic!("the loop ended: {result:?}"),
        () = tokio::time::sleep(Duration::from_secs(60)) => {}
    }
    assert_eq!(air.sets, []);
}
