// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the play on a paused clock: the ticks, each event at its own time or its node's turn
//! and what it acts on, and the failures that end it.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::pin::pin;

use futures::FutureExt as _;
use rstest::rstest;
use skein_common::identity::MacAddress;
use skein_common::testing::{ms, node_id, secs};
use skein_sim_model::link::CUT_SNR;
use skein_sim_model::scenario::{EventKind, ImageConfig, Run};
use skein_sim_model::testing::static_node;
use tempfile::TempDir;
use tracing::Level;

use super::*;
use crate::testbed::air::tests::{apply, apply_gray, expected, expected_gray, plan, snrs};
use crate::testbed::csv::CsvError;
use crate::testbed::fakes::{
    self, Call, CallLog, FakePorts, FakePrepared, FakeStarted, Fakes, Rule, event_log, ports, run,
    walker,
};
use crate::testbed::lifecycle::Ports;
use crate::testbed::netlink::NetlinkError;
use crate::testbed::plan::{LinkState, Netns, Plan};
use crate::testbed::ports::{LinkError, Medium as _, RadarError};
use crate::testbed::wmediumd::WmediumdConfig;
use crate::testbed::wserver::{LinkUpdate, SnrUpdate, WserverError};

/// What a play of `run` acts on, as its setup leaves it: fakes whose calls go into a log, every
/// node with its namespaces made and its container prepared, and the run's events on them.
struct Bench {
    ports: FakePorts,
    config: WmediumdConfig,
    nodes: UpNodes<FakePrepared>,
}

/// Every node of `plan`, its namespaces made and its container prepared, as a setup leaves them.
fn up_nodes(plan: &Plan) -> Vec<UpNode<FakePrepared>> {
    plan.nodes()
        .iter()
        .map(|bed| {
            let own = NetnsFd::fake(bed.netns());
            let eud = bed
                .eud_link()
                .map(|link| NetnsFd::fake(link.eud_end().netns()));
            UpNode::new(bed.clone(), own, eud, FakePrepared::new(bed.id()))
                .map_err(|unplaced| unplaced.misplaced)
                .expect("each namespace its own")
        })
        .collect()
}

/// `nodes` with the events of `run` placed on them.
fn placed(nodes: Vec<UpNode<FakePrepared>>, run: &Run) -> UpNodes<FakePrepared> {
    UpNodes::place(nodes, run.events())
        .map_err(|(unheld, _)| unheld)
        .expect("every event on a node of the run")
}

impl Bench {
    fn new(run: &Run, log: &CallLog) -> Self {
        let plan = Plan::of_run(run, &ImageConfig::reference());
        Self {
            ports: ports(log),
            config: WmediumdConfig::of(&plan),
            nodes: placed(up_nodes(&plan), run),
        }
    }

    /// The same, whose medium refuses every set.
    fn refusing_sets(self) -> Self {
        Self {
            ports: Ports {
                medium: self.ports.medium.refusing_sets_after(0),
                ..self.ports
            },
            ..self
        }
    }

    /// The medium, started: it records each set as a call.
    fn medium(&mut self) -> FakeStarted {
        let (started, _watch) = self
            .ports
            .medium
            .start(&self.config)
            .now_or_never()
            .expect("the fake starts at once")
            .expect("started");
        started
    }

    fn targets(&mut self) -> Targets<'_, Fakes> {
        Targets {
            radios: &self.ports.radios,
            links: &self.ports.links,
            radar: &mut self.ports.radar,
            containers: &self.ports.containers,
            nodes: &self.nodes,
        }
    }
}

/// The file of a log of [`temp_log`].
const EVENTS: &str = "events.csv";

/// An event log in a directory of its own, which goes when it is dropped.
fn temp_log() -> (TempDir, EventLog) {
    let dir = tempfile::tempdir().expect("a directory");
    let log = EventLog::start(&dir.path().join(EVENTS)).expect("started");
    (dir, log)
}

/// The rows a play wrote into the log in `dir`, read back while the log is open: each was written
/// out at once.
fn logged(dir: &TempDir) -> Vec<EventRow> {
    log::testing::read_rows(&dir.path().join(EVENTS))
}

/// Each set a medium took, at the run's time it came.
type Sets = Vec<(Duration, Vec<LinkUpdate>)>;

/// Plays `run` from now for `seconds`, with fakes whose calls go into `log`, on the fake medium;
/// returns the sets it took and the rows.
async fn play_for(run: &Run, log: &CallLog, seconds: u64) -> (Sets, Vec<EventRow>) {
    let (_, rows, sets) = play_on_the_medium(run, log, seconds).await;
    (sets, rows)
}

#[tokio::test(start_paused = true)]
async fn the_links_follow_a_walker_every_tenth_of_a_second() {
    let run = run(&[static_node(1, 0.0), walker(9)].concat());
    let (sets, _) = play_for(&run, &CallLog::default(), 30).await;
    assert!(!sets.is_empty(), "the walker's links changed in 30 s");
    for (t, updates) in &sets {
        assert!(!updates.is_empty(), "only changes are sent");
        assert_eq!(t.as_millis() % 100, 0, "on a tick: {t:?}");
        assert!(*t >= UPDATE_PERIOD, "t = 0 was set before the boot");
    }
}

#[tokio::test(start_paused = true)]
async fn a_still_run_without_events_sends_nothing_after_t_0() {
    let run = run(&[static_node(1, 0.0), static_node(4, 150.0)].concat());
    let (sets, rows) = play_for(&run, &CallLog::default(), 60).await;
    assert_eq!(sets, []);
    assert_eq!(rows, []);
}

#[tokio::test(start_paused = true)]
async fn each_link_event_sets_its_links_at_its_own_time_and_a_jammer_also_at_its_end() {
    // Times off the 100-ms grid: an event does not wait for the next tick.
    let events = "[[events]]\nat_s = 1.25\nkind = \"link_degrade\"\nnodes = [1, 4]\n\
                  band = \"mesh24\"\nattenuation_db = 6\n\
                  [[events]]\nat_s = 2.05\nkind = \"jam_band\"\nnode = 4\nband = \"mesh24\"\n\
                  interference_dbm = -85\nduration_s = 1\n\
                  [[events]]\nat_s = 4\nkind = \"link_cut\"\nnodes = [4, 1]\n\
                  [[events]]\nat_s = 5.55\nkind = \"link_restore\"\nnodes = [1, 4]\n";
    let run = run(&[
        static_node(1, 0.0),
        static_node(4, 100.0),
        static_node(7, 200.0),
        events.to_owned(),
    ]
    .concat());
    let (sets, rows) = play_for(&run, &CallLog::default(), 10).await;
    let times: Vec<(u128, usize)> = sets
        .iter()
        .map(|(t, updates)| (t.as_millis(), updates.len()))
        .collect();
    // The degradation's two directions on mesh24; the jammer's links into node 4 on mesh24 at its
    // start and its end; the cut's and the restore's four, both bands.
    assert_eq!(
        times,
        [(1250, 2), (2050, 2), (3050, 2), (4000, 4), (5550, 4)]
    );
    // What was sent is always the plan's table at that time.
    let plan = plan(&run);
    let mut held: BTreeMap<(MacAddress, MacAddress), i32> = expected(&plan.at(Duration::ZERO));
    for (t, updates) in &sets {
        apply(&mut held, updates);
        assert_eq!(held, expected(&plan.at(*t)), "{t:?}");
    }
    // A row for each, and one for the jammer's end, with what they act on and the links they set.
    let row = |at_ms, kind, nodes: (u8, Option<u8>), band, detail| EventRow {
        at: Duration::from_millis(at_ms),
        kind,
        node: Some(node_id(nodes.0)),
        peer: nodes.1.map(node_id),
        band,
        late: Duration::ZERO,
        detail,
    };
    let mesh24 = Some(Band::Mesh24);
    let medium = |links| Detail::Medium { links };
    assert_eq!(
        rows,
        [
            row(
                1250,
                EventKind::LinkDegrade,
                (1, Some(4)),
                mesh24,
                medium(2)
            ),
            row(2050, EventKind::JamBand, (4, None), mesh24, medium(2)),
            row(
                3050,
                EventKind::JamBand,
                (4, None),
                mesh24,
                Detail::JamEnd { links: 2 }
            ),
            row(4000, EventKind::LinkCut, (1, Some(4)), None, medium(4)),
            row(5550, EventKind::LinkRestore, (1, Some(4)), None, medium(4)),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_gray_link_sets_its_flag_alone_its_cut_the_snr_and_the_flag_and_each_row_counts_its_directions()
 {
    // ADR-204: the gray link keeps its SNR; its cut sets both the SNR and the flag of each of its
    // directions, each counted once; the restore gives back the SNR, the flag already clear.
    let events = "[[events]]\nat_s = 1\nkind = \"link_gray\"\nnodes = [1, 4]\n\
                  [[events]]\nat_s = 2\nkind = \"link_cut\"\nnodes = [4, 1]\n\
                  [[events]]\nat_s = 3\nkind = \"link_restore\"\nnodes = [1, 4]\n";
    let run = run(&[
        static_node(1, 0.0),
        static_node(4, 100.0),
        events.to_owned(),
    ]
    .concat());
    let (sets, rows) = play_for(&run, &CallLog::default(), 5).await;
    let kinds: Vec<(u128, usize, usize)> = sets
        .iter()
        .map(|(t, updates)| {
            let snr = updates
                .iter()
                .filter(|u| matches!(u, LinkUpdate::Snr(_)))
                .count();
            (t.as_millis(), snr, updates.len() - snr)
        })
        .collect();
    // (time, SNR updates, gray updates): both bands, both ways.
    assert_eq!(kinds, [(1000, 0, 4), (2000, 4, 4), (3000, 4, 0)]);
    assert_each_set_holds_the_links_of_its_time(&run, &sets, Duration::ZERO);
    let rows: Vec<_> = rows.iter().map(|r| (r.kind, r.detail)).collect();
    let medium = |links| Detail::Medium { links };
    assert_eq!(
        rows,
        [
            (EventKind::LinkGray, medium(4)),
            (EventKind::LinkCut, medium(4)),
            (EventKind::LinkRestore, medium(4)),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_link_event_without_a_band_acts_on_the_bands_both_nodes_run() {
    // Node 2 flies (`uas`: no mesh5, 05 A4), so its link to node 1 runs mesh24 alone (ADR-107).
    let events = "[[events]]\nat_s = 1\nkind = \"link_cut\"\nnodes = [1, 2]\n\
                  [[events]]\nat_s = 2\nkind = \"link_restore\"\nnodes = [2, 1]\n";
    let run = run(&[
        static_node(1, 0.0),
        static_node(2, 100.0),
        "[nodes.settings]\nnode.mounting = \"uas\"\n".to_owned(),
        events.to_owned(),
    ]
    .concat());
    let (sets, rows) = play_for(&run, &CallLog::default(), 5).await;
    let mesh24 = |n: u8| Radio::new(node_id(n), Band::Mesh24).address();
    let sets: Vec<(u128, Vec<(MacAddress, MacAddress)>)> = sets
        .iter()
        .map(|(t, updates)| {
            let ends = updates.iter().map(LinkUpdate::direction).collect();
            (t.as_millis(), ends)
        })
        .collect();
    let both_ways = vec![(mesh24(1), mesh24(2)), (mesh24(2), mesh24(1))];
    assert_eq!(sets, [(1000, both_ways.clone()), (2000, both_ways)]);
    let rows: Vec<_> = rows.iter().map(|r| (r.kind, r.band, r.detail)).collect();
    assert_eq!(
        rows,
        [
            (
                EventKind::LinkCut,
                Some(Band::Mesh24),
                Detail::Medium { links: 2 }
            ),
            (
                EventKind::LinkRestore,
                Some(Band::Mesh24),
                Detail::Medium { links: 2 }
            ),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn eud_events_set_the_euds_end_and_radar_pulses_on_the_nodes_mesh5() {
    let events = "[[events]]\nat_s = 1\nkind = \"eud_detach\"\nnode = 1\n\
                  [[events]]\nat_s = 2\nkind = \"eud_attach\"\nnode = 1\n\
                  [[events]]\nat_s = 3\nkind = \"radar\"\nnode = 4\n\
                  [[events]]\nat_s = 4\nkind = \"uplink_down\"\nnode = 1\n";
    let run = run(&[
        static_node(1, 0.0),
        "eud = { attached = true }\n[nodes.settings]\ngateway.uplink_enabled = true\n".to_owned(),
        static_node(4, 100.0),
        events.to_owned(),
    ]
    .concat());
    let log = CallLog::default();
    let start = Instant::now();
    let mut links = LinkUpdates::new(plan(&run));
    links.changes_at(Duration::ZERO);
    let mut bench = Bench::new(&run, &log);
    let mut air = bench.medium();
    // The play's calls come after the medium's start.
    let started = log.calls().len();
    let targets = bench.targets();
    let (dir, mut events) = temp_log();
    let mut played = pin!(play(&mut air, &mut links, targets, &mut events, start));
    let eud = Netns::Eud(node_id(1));
    for (until_ms, calls) in [
        (999, vec![]),
        (1000, vec![Call::SetLinkState(eud, LinkState::Down)]),
        (
            2000,
            vec![
                Call::SetLinkState(eud, LinkState::Down),
                Call::SetLinkState(eud, LinkState::Up),
            ],
        ),
        (
            3000,
            vec![
                Call::SetLinkState(eud, LinkState::Down),
                Call::SetLinkState(eud, LinkState::Up),
                Call::SimulateRadar(Radio::new(node_id(4), Band::Mesh5)),
            ],
        ),
    ] {
        tokio::select! {
            result = &mut played => panic!("the play ended: {result:?}"),
            () = tokio::time::sleep_until(
                start.checked_add(Duration::from_millis(until_ms)).expect("an instant"),
            ) => {}
        }
        // Let what is due at this instant run.
        tokio::select! {
            result = &mut played => panic!("the play ended: {result:?}"),
            () = tokio::task::yield_now() => {}
        }
        assert_eq!(log.calls()[started..], calls, "at {until_ms} ms");
    }
    // The uplink's event acts on nothing until S6.01.
    tokio::select! {
        result = &mut played => panic!("the play ended: {result:?}"),
        () = tokio::time::sleep(Duration::from_secs(10)) => {}
    }
    assert_eq!(log.calls()[started..].len(), 3);
    let rows: Vec<_> = logged(&dir)
        .iter()
        .map(|row| (row.at.as_secs(), row.kind, row.node, row.band, row.detail))
        .collect();
    let (one, four) = (Some(node_id(1)), Some(node_id(4)));
    assert_eq!(
        rows,
        [
            (1, EventKind::EudDetach, one, None, Detail::Plain),
            (2, EventKind::EudAttach, one, None, Detail::Plain),
            (3, EventKind::Radar, four, Some(Band::Mesh5), Detail::Plain),
            (4, EventKind::UplinkDown, one, None, Detail::Placeholder),
        ]
    );
}

/// Plays `run`'s events from now with the fakes in `bench` until the play fails, which it must
/// within a minute.
async fn failure(run: &Run, mut bench: Bench) -> PlayError {
    let mut air = bench.medium();
    let start = Instant::now();
    let mut links = LinkUpdates::new(plan(run));
    links.changes_at(Duration::ZERO);
    let targets = bench.targets();
    let mut events = event_log();
    tokio::select! {
        result = play(&mut air, &mut links, targets, &mut events, start) => match result {
            Err(e) => e,
            Ok(never) => match never {},
        },
        () = tokio::time::sleep(Duration::from_secs(60)) => panic!("the play goes on"),
    }
}

#[tokio::test(start_paused = true)]
async fn the_play_stops_at_the_first_update_or_event_that_fails() {
    let radar = "[[events]]\nat_s = 3\nkind = \"radar\"\nnode = 4\n";
    let still_run = run(&[static_node(1, 0.0), static_node(4, 100.0), radar.to_owned()].concat());
    let start = Instant::now();
    let log = CallLog::with([Rule::fail(Call::SimulateRadar(Radio::new(
        node_id(4),
        Band::Mesh5,
    )))]);
    let bench = Bench::new(&still_run, &log);
    let failed = failure(&still_run, bench).await;
    assert!(
        matches!(
            &failed,
            PlayError::Event { event, source: PortError::Radar(RadarError::File(_)) }
                if event.action == Action::Radar { node: node_id(4) }
        ),
        "{failed:?}"
    );
    assert_eq!(Instant::now() - start, Duration::from_secs(3));
    assert_eq!(failed.kind(), "event-failed");
    assert_eq!(failed.to_string(), "3 s: radar on node 4");

    // A link event whose update is refused.
    let cut = "[[events]]\nat_s = 2\nkind = \"link_cut\"\nnodes = [1, 4]\n";
    let cut_run = run(&[static_node(1, 0.0), static_node(4, 100.0), cut.to_owned()].concat());
    let bench = Bench::new(&cut_run, &CallLog::default()).refusing_sets();
    let failed = failure(&cut_run, bench).await;
    assert!(
        matches!(
            failed,
            PlayError::Event {
                source: PortError::Medium(MediumError::Wserver(WserverError::StationNotFound)),
                ..
            }
        ),
        "{failed:?}"
    );

    // A tick's update refused: a walker's links change within the first ticks.
    let walking = run(&[static_node(1, 0.0), walker(9)].concat());
    let bench = Bench::new(&walking, &CallLog::default()).refusing_sets();
    let failed = failure(&walking, bench).await;
    assert!(
        matches!(
            failed,
            PlayError::Links(MediumError::Wserver(WserverError::StationNotFound))
        ),
        "{failed:?}"
    );
    assert_eq!(failed.kind(), "links-failed");
}

#[rstest]
// Node 1 has an EUD, node 4 none.
#[case::node_1_with_its_eud(1, Netns::Node(node_id(1)), Some(Netns::Eud(node_id(1))), None)]
#[case::node_4_alone(4, Netns::Node(node_id(4)), None, None)]
#[case::in_another_nodes_namespace(
    4,
    Netns::Node(node_id(1)),
    None,
    Some((Netns::Node(node_id(4)), Netns::Node(node_id(1))))
)]
#[case::its_euds_end_in_another_euds_namespace(
    1,
    Netns::Node(node_id(1)),
    Some(Netns::Eud(node_id(4))),
    Some((Netns::Eud(node_id(1)), Netns::Eud(node_id(4))))
)]
#[case::its_eud_without_a_namespace(
    1,
    Netns::Node(node_id(1)),
    None,
    Some((Netns::Eud(node_id(1)), Netns::Node(node_id(1))))
)]
#[case::a_namespace_for_an_eud_it_lacks(
    4,
    Netns::Node(node_id(4)),
    Some(Netns::Eud(node_id(4))),
    Some((Netns::Node(node_id(4)), Netns::Eud(node_id(4))))
)]
fn a_node_is_up_only_with_its_own_namespace_and_its_euds_if_it_has_one(
    #[case] node: u8,
    #[case] own: Netns,
    #[case] eud: Option<Netns>,
    #[case] misplaced: Option<(Netns, Netns)>,
) {
    let plan = Plan::of_nodes([(node_id(1), Some(EudLink::Attached)), (node_id(4), None)]);
    let bed = plan
        .nodes()
        .iter()
        .find(|bed| bed.id() == node_id(node))
        .expect("a node of the plan")
        .clone();
    let made = UpNode::new(
        bed,
        NetnsFd::fake(own),
        eud.map(NetnsFd::fake),
        FakePrepared::new(node_id(node)),
    );
    let refused = made.err().map(|unplaced| {
        // Every part given back, for the removal.
        assert_eq!(unplaced.own.netns(), own);
        assert_eq!(unplaced.eud.as_ref().map(NetnsFd::netns), eud);
        (unplaced.misplaced.own, unplaced.misplaced.given)
    });
    assert_eq!(refused, misplaced);
}

#[test]
fn an_event_on_something_the_testbed_does_not_have_is_refused_before_the_play() {
    // The testbed is the plan's nodes, so a plan's events never are (`UpNodes::place`): here the
    // nodes of another plan stand for a testbed that lacks what the events act on.
    let detach = "[[events]]\nat_s = 1\nkind = \"eud_detach\"\nnode = 1\n";
    let with_eud = run(&[
        static_node(1, 0.0),
        "eud = { attached = true }\n".to_owned(),
        detach.to_owned(),
    ]
    .concat());
    let without_eud = Plan::of_nodes([(node_id(1), None)]);
    let (failed, _) =
        UpNodes::place(up_nodes(&without_eud), with_eud.events()).expect_err("no EUD to detach");
    assert!(
        matches!(failed, NotHeld(netns) if netns == Netns::Eud(node_id(1))),
        "{failed:?}"
    );
    assert_eq!(failed.kind(), "netns-not-held");

    let crash = "[[events]]\nat_s = 1\nkind = \"crash\"\nnode = 1\n";
    let crashing = run(&[static_node(1, 0.0), crash.to_owned()].concat());
    let other_node = Plan::of_nodes([(node_id(4), None)]);
    let (failed, _) =
        UpNodes::place(up_nodes(&other_node), crashing.events()).expect_err("no node 1 to crash");
    assert!(
        matches!(failed, NotHeld(netns) if netns == Netns::Node(node_id(1))),
        "{failed:?}"
    );
}

#[test]
fn a_jammers_end_comes_before_the_events_of_its_time_and_one_without_an_end_has_none() {
    let events = "[[events]]\nat_s = 1\nkind = \"jam_band\"\nnode = 1\nband = \"mesh24\"\n\
                  interference_dbm = -80\nduration_s = 2\n\
                  [[events]]\nat_s = 3\nkind = \"jam_band\"\nnode = 1\nband = \"mesh24\"\n\
                  interference_dbm = -70\n\
                  [[events]]\nat_s = 3\nkind = \"radar\"\nnode = 4\n";
    let run = run(&[
        static_node(1, 0.0),
        static_node(4, 100.0),
        events.to_owned(),
    ]
    .concat());
    let plan = Plan::of_run(&run, &ImageConfig::reference());
    let nodes = placed(up_nodes(&plan), &run);
    let cues: Vec<(u64, &str)> = nodes
        .cues
        .iter()
        .map(|cue| {
            let what = match cue {
                Cue::Medium(event)
                | Cue::Uplink(event)
                | Cue::Turn(_, event, _)
                | Cue::Eud(_, event, _) => event.action.kind().into(),
                Cue::JamEnds { .. } => "end",
            };
            (cue.at().as_secs(), what)
        })
        .collect();
    assert_eq!(
        cues,
        [(1, "jam_band"), (3, "end"), (3, "jam_band"), (3, "radar")]
    );
}

/// Nodes 1, with an EUD, 4 and 7, 100 m apart in line, and `events`.
fn line(events: &str) -> Run {
    run(&[
        static_node(1, 0.0),
        "eud = { attached = true }\n".to_owned(),
        static_node(4, 100.0),
        static_node(7, 200.0),
        events.to_owned(),
    ]
    .concat())
}

/// A power event on a node.
fn power(at: u64, kind: &str, node: u8) -> String {
    format!("[[events]]\nat_s = {at}\nkind = \"{kind}\"\nnode = {node}\n")
}

/// What a play did: the calls it made, each at its run time in ms, the rows it wrote, and the sets
/// the medium took.
type Played = (Vec<(u128, Call)>, Vec<EventRow>, Sets);

/// Plays `run` from now for `seconds` with fakes whose calls go into `log`, on the fake medium;
/// returns the calls the play made, each at its run time in ms.
async fn played(run: &Run, log: &CallLog, seconds: u64) -> Vec<(u128, Call)> {
    play_on_the_medium(run, log, seconds).await.0
}

/// The same, and the rows the play wrote.
async fn played_and_logged(
    run: &Run,
    log: &CallLog,
    seconds: u64,
) -> (Vec<(u128, Call)>, Vec<EventRow>) {
    let (calls, rows, _) = play_on_the_medium(run, log, seconds).await;
    (calls, rows)
}

/// The same, and every update the medium took.
async fn played_and_set(
    run: &Run,
    log: &CallLog,
    seconds: u64,
) -> (Vec<(u128, Call)>, Vec<LinkUpdate>) {
    let (calls, _, sets) = play_on_the_medium(run, log, seconds).await;
    (calls, sets.into_iter().flat_map(|(_, set)| set).collect())
}

/// Plays `run` from now for `seconds` with fakes whose calls go into `log`, on the fake medium.
async fn play_on_the_medium(run: &Run, log: &CallLog, seconds: u64) -> Played {
    let mut bench = Bench::new(run, log);
    let medium = bench.ports.medium.clone();
    let mut air = bench.medium();
    let made = log.calls().len();
    let start = Instant::now();
    let mut links = LinkUpdates::new(plan(run));
    links.changes_at(Duration::ZERO);
    let targets = bench.targets();
    let (dir, mut events) = temp_log();
    tokio::select! {
        result = play(&mut air, &mut links, targets, &mut events, start) => {
            panic!("the play ended: {result:?}");
        }
        () = tokio::time::sleep(Duration::from_secs(seconds)) => {}
    }
    let calls = log.timed_calls()[made..]
        .iter()
        .map(|&(at, call)| (at.duration_since(start).as_millis(), call))
        .collect();
    let sets = medium
        .sets()
        .into_iter()
        .map(|(at, set)| (at.duration_since(start), set))
        .collect();
    (calls, logged(&dir), sets)
}

/// Node `n`'s radios made again in its namespace, as a power-on makes them.
fn built(at: u128, n: u8) -> Vec<(u128, Call)> {
    [Band::Mesh24, Band::Mesh5]
        .into_iter()
        .flat_map(|band| {
            let radio = Radio::new(node_id(n), band);
            [
                (at, Call::CreateRadio(radio)),
                (at, Call::MoveRadio(radio, Netns::Node(node_id(n)))),
            ]
        })
        .collect()
}

/// Node `n` off the air: its links cut (`links` directions), its EUD port down if it has one (node
/// 1 does).
fn off(at: u128, n: u8, links: usize) -> Vec<(u128, Call)> {
    let cut = (links > 0).then_some((at, Call::SetLinks(links)));
    let eud = (n == 1).then_some((
        at,
        Call::SetLinkState(Netns::Node(node_id(n)), LinkState::Down),
    ));
    cut.into_iter().chain(eud).collect()
}

/// Node `n` cleared: its interfaces out of their masters, then its radios destroyed, then its
/// namespace cleared, its EUD port kept down if it has one (node 1 does).
fn cleared(at: u128, n: u8) -> [(u128, Call); 3] {
    let eud = (n == 1).then_some(LinkState::Down);
    let netns = Netns::Node(node_id(n));
    [
        (at, Call::DetachNode(netns)),
        (at, Call::DestroyNodeRadios(node_id(n))),
        (at, Call::ClearNode(netns, eud)),
    ]
}

#[tokio::test(start_paused = true)]
async fn a_crash_takes_its_node_off_the_air_at_once_then_kills_its_container() {
    let run = line(&power(5, "crash", 1));
    let log = CallLog::with([Rule::lasting(
        Call::CrashContainer(node_id(1)),
        Duration::from_secs(1),
    )]);
    let (calls, cut) = played_and_set(&run, &log, 30).await;
    // Node 1's links to 4 and 7, both ways, both bands: 8 directions, and its EUD port; then the
    // kill, then the radios and the namespace. It stays off.
    let mut expected = off(5000, 1, 8);
    expected.push((5000, Call::CrashContainer(node_id(1))));
    expected.extend(cleared(6000, 1));
    assert_eq!(calls, expected);
    assert!(
        snrs(&cut[cut.len() - 8..]).iter().all(|u| u.snr == CUT_SNR),
        "{cut:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_node_down_shuts_its_container_down_before_its_node_leaves_the_air() {
    let run = line(&power(5, "node_down", 4));
    let log = CallLog::with([Rule::lasting(
        Call::ShutDownContainer(node_id(4)),
        Duration::from_secs(3),
    )]);
    let calls = played(&run, &log, 30).await;
    let mut expected = vec![(5000, Call::ShutDownContainer(node_id(4)))];
    expected.extend(off(8000, 4, 8));
    expected.extend(cleared(8000, 4));
    assert_eq!(calls, expected);
}

#[tokio::test(start_paused = true)]
async fn a_node_up_builds_its_node_boots_it_and_only_then_puts_it_on_the_air() {
    let run = line(&[power(5, "crash", 7), power(10, "node_up", 7)].concat());
    let log = CallLog::with([Rule::lasting(
        Call::BootContainer(node_id(7)),
        Duration::from_secs(4),
    )]);
    let first = {
        let mut links = LinkUpdates::new(plan(&run));
        links.changes_at(Duration::ZERO)
    };
    let (calls, updates) = played_and_set(&run, &log, 30).await;
    let mut expected = off(5000, 7, 8);
    expected.push((5000, Call::CrashContainer(node_id(7))));
    expected.extend(cleared(5000, 7));
    expected.extend(built(10_000, 7));
    expected.push((10_000, Call::BootContainer(node_id(7))));
    expected.push((14_000, Call::SetLinks(8)));
    assert_eq!(calls, expected);
    // Back to what the budget gives, as set before the first boot.
    let back: BTreeMap<_, _> = snrs(&updates[updates.len() - 8..])
        .iter()
        .map(|u| ((u.from, u.to), u.snr))
        .collect();
    let first = snrs(&first);
    for (ends, snr) in &back {
        let before = first
            .iter()
            .find(|u| (u.from, u.to) == *ends)
            .expect("set at t = 0");
        assert_eq!(*snr, before.snr, "{ends:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_reboot_is_a_node_down_then_a_node_up() {
    let run = line(&power(5, "reboot", 1));
    let log = CallLog::with([
        Rule::lasting(Call::ShutDownContainer(node_id(1)), Duration::from_secs(3)),
        Rule::lasting(Call::BootContainer(node_id(1)), Duration::from_secs(4)),
    ]);
    let (calls, rows) = played_and_logged(&run, &log, 30).await;
    let mut expected = vec![(5000, Call::ShutDownContainer(node_id(1)))];
    expected.extend(off(8000, 1, 8));
    expected.extend(cleared(8000, 1));
    expected.extend(built(8000, 1));
    expected.push((8000, Call::BootContainer(node_id(1))));
    expected.push((12_000, Call::SetLinks(8)));
    assert_eq!(calls, expected);
    // Its row: from 5 s, off the air at 8 s and on at 12 s; done once on.
    let reboot = run.events().iter().next().expect("the reboot").action;
    let power = Detail::Power {
        took: secs(7.0),
        off: Some(secs(8.0)),
        on: Some(secs(12.0)),
    };
    assert_eq!(
        rows,
        [EventRow::of(reboot, secs(5.0), Duration::ZERO, power)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_nodes_events_take_their_turn_and_hold_up_no_other_event() {
    // Node 1 reboots from 5 s to 12 s; its radar at 6 s waits for it. Node 4 crashes at 6 s and
    // the link 1–7 is cut at 7 s, while node 1's shutdown goes on.
    let run = line(
        &[
            power(5, "reboot", 1),
            power(6, "radar", 1),
            power(6, "crash", 4),
            "[[events]]\nat_s = 7\nkind = \"link_cut\"\nnodes = [1, 7]\n".to_owned(),
        ]
        .concat(),
    );
    let log = CallLog::with([
        Rule::lasting(Call::ShutDownContainer(node_id(1)), Duration::from_secs(3)),
        Rule::lasting(Call::BootContainer(node_id(1)), Duration::from_secs(4)),
    ]);
    let (calls, rows) = played_and_logged(&run, &log, 30).await;
    let mut expected = vec![(5000, Call::ShutDownContainer(node_id(1)))];
    // Node 4's links to 1 and 7: 8 directions.
    expected.extend(off(6000, 4, 8));
    expected.push((6000, Call::CrashContainer(node_id(4))));
    expected.extend(cleared(6000, 4));
    expected.push((7000, Call::SetLinks(4)));
    // Node 1's links are all cut already, by node 4's crash and the link's cut: nothing to set
    // when it goes off or comes back.
    expected.extend(off(8000, 1, 0));
    expected.extend(cleared(8000, 1));
    expected.extend(built(8000, 1));
    expected.push((8000, Call::BootContainer(node_id(1))));
    expected.push((
        12_000,
        Call::SimulateRadar(Radio::new(node_id(1), Band::Mesh5)),
    ));
    assert_eq!(calls, expected);
    // Each row once its event is done; the radar 6 s late, after node 1's turn.
    let rows: Vec<(EventKind, u64, u128)> = rows
        .iter()
        .map(|row| (row.kind, row.at.as_secs(), row.late.as_millis()))
        .collect();
    assert_eq!(
        rows,
        [
            (EventKind::Crash, 6, 0),
            (EventKind::LinkCut, 7, 0),
            (EventKind::Reboot, 5, 0),
            (EventKind::Radar, 6, 6000),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_nodes_clear_holds_up_no_tick_and_no_other_nodes_link_event() {
    // Node 1 crashes at 5 s and its radios take 2.5 s to go, a long clear, as one with its radios
    // still in `bat0` took (#539); the link 4–7 is cut at 6 s, during the clear; node 9 walks all
    // along.
    let run = line(
        &[
            walker(9),
            power(5, "crash", 1),
            "[[events]]\nat_s = 6\nkind = \"link_cut\"\nnodes = [4, 7]\n".to_owned(),
        ]
        .concat(),
    );
    let log = CallLog::with([Rule::lasting(
        Call::DestroyNodeRadios(node_id(1)),
        Duration::from_millis(2500),
    )]);
    let (calls, rows) = played_and_logged(&run, &log, 10).await;
    let clear: Vec<_> = calls
        .iter()
        .copied()
        .filter(|(_, call)| {
            matches!(
                call,
                Call::DetachNode(_) | Call::DestroyNodeRadios(_) | Call::ClearNode(..)
            )
        })
        .collect();
    let node1 = Netns::Node(node_id(1));
    assert_eq!(
        clear,
        [
            (5000, Call::DetachNode(node1)),
            (5000, Call::DestroyNodeRadios(node_id(1))),
            (7500, Call::ClearNode(node1, Some(LinkState::Down))),
        ]
    );
    // The cut at its own time, and the crash done once its node is cleared.
    let took = |detail| match detail {
        Detail::Power { took, .. } => Some(took),
        Detail::Plain | Detail::Medium { .. } | Detail::JamEnd { .. } | Detail::Placeholder => None,
    };
    let rows: Vec<(EventKind, u64, u128, Option<Duration>)> = rows
        .iter()
        .map(|row| {
            (
                row.kind,
                row.at.as_secs(),
                row.late.as_millis(),
                took(row.detail),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (EventKind::LinkCut, 6, 0, None),
            (EventKind::Crash, 5, 0, Some(Duration::from_millis(2500))),
        ]
    );
    // The links kept following node 9 during the clear, on the ticks.
    let ticks: Vec<u128> = calls
        .iter()
        .filter(|&&(at, call)| {
            matches!(call, Call::SetLinks(_)) && at > 5000 && at < 7500 && at != 6000
        })
        .map(|&(at, _)| at)
        .collect();
    assert!(!ticks.is_empty(), "no tick during the clear: {calls:?}");
    assert!(ticks.iter().all(|at| at % 100 == 0), "{ticks:?}");
}

#[tokio::test(start_paused = true)]
async fn a_nodes_build_holds_up_no_other_nodes_link_event() {
    // Node 7 crashes at 1 s and is up again at 5 s; its first radio takes 2 s to make. The link
    // 1–4 is cut at 6 s, during the build.
    let run = line(
        &[
            power(1, "crash", 7),
            power(5, "node_up", 7),
            "[[events]]\nat_s = 6\nkind = \"link_cut\"\nnodes = [1, 4]\n".to_owned(),
        ]
        .concat(),
    );
    let first = Radio::new(node_id(7), Band::Mesh24);
    let log = CallLog::with([Rule::lasting(
        Call::CreateRadio(first),
        Duration::from_secs(2),
    )]);
    let (calls, rows) = played_and_logged(&run, &log, 30).await;
    let mut expected = off(1000, 7, 8);
    expected.push((1000, Call::CrashContainer(node_id(7))));
    expected.extend(cleared(1000, 7));
    expected.push((5000, Call::CreateRadio(first)));
    expected.push((6000, Call::SetLinks(4)));
    expected.extend(built(7000, 7).into_iter().skip(1));
    expected.push((7000, Call::BootContainer(node_id(7))));
    expected.push((7000, Call::SetLinks(8)));
    assert_eq!(calls, expected);
    let rows: Vec<(EventKind, u64, u128)> = rows
        .iter()
        .map(|row| (row.kind, row.at.as_secs(), row.late.as_millis()))
        .collect();
    assert_eq!(
        rows,
        [
            (EventKind::Crash, 1, 0),
            (EventKind::LinkCut, 6, 0),
            (EventKind::NodeUp, 5, 0),
        ]
    );
}

/// Node 1's EUD unplugged at 5.85 s. The play waits for its veth end, which [`stall`] makes take
/// 300 ms, so the play stalls until 6.15 s, past the ticks of 5.9, 6.0 and 6.1 s.
const STALL: &str = "[[events]]\nat_s = 5.85\nkind = \"eud_detach\"\nnode = 1\n";

/// The cut of 1–4 at 5.95 s, during [`STALL`]: it comes 200 ms late.
const LATE_CUT: &str = "[[events]]\nat_s = 5.95\nkind = \"link_cut\"\nnodes = [1, 4]\n";

/// What makes [`STALL`] stall: node 1's EUD end takes 300 ms to go down.
fn stall() -> Rule {
    Rule::lasting(
        Call::SetLinkState(Netns::Eud(node_id(1)), LinkState::Down),
        Duration::from_millis(300),
    )
}

/// Checks that after each of `sets` from `from` on, the medium holds `run`'s links at the set's
/// own time: no set takes a link back to an earlier time. `sets` are all a play's, from t = 0.
fn assert_each_set_holds_the_links_of_its_time(
    run: &Run,
    sets: &[(Duration, Vec<LinkUpdate>)],
    from: Duration,
) {
    let plan = plan(run);
    let mut held = expected(&plan.at(Duration::ZERO));
    let mut gray = expected_gray(&plan.at(Duration::ZERO));
    for (t, updates) in sets {
        apply(&mut held, updates);
        apply_gray(&mut gray, updates);
        if *t >= from {
            assert_eq!(held, expected(&plan.at(*t)), "after the set at {t:?}");
            assert_eq!(gray, expected_gray(&plan.at(*t)), "after the set at {t:?}");
        }
    }
}

/// The four directions of the cut of 1–4, on both bands.
fn cut_1_4() -> Vec<LinkUpdate> {
    [Band::Mesh24, Band::Mesh5]
        .into_iter()
        .flat_map(|band| {
            let radio = |n| Radio::new(node_id(n), band).address();
            [(1, 4), (4, 1)].map(|(from, to)| {
                LinkUpdate::Snr(SnrUpdate {
                    from: radio(from),
                    to: radio(to),
                    snr: CUT_SNR,
                })
            })
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_link_event_done_late_sets_the_links_of_the_time_it_is_done_and_no_set_goes_back() {
    // Node 9 walks all along; the cut comes at the end of the stall, before the late tick.
    let run = line(&[walker(9), STALL.to_owned(), LATE_CUT.to_owned()].concat());
    let (sets, rows) = play_for(&run, &CallLog::with([stall()]), 10).await;
    // Neither the cut's own 5.95 s nor the late tick's 5.9 s: the walker's links where it is
    // then, and the cut kept.
    assert_each_set_holds_the_links_of_its_time(&run, &sets, Duration::ZERO);
    // Nothing during the stall, and at its end a single set: the cut's, with the walker's links
    // that changed since the tick of 5.8 s.
    let stalled: Vec<(u128, &[LinkUpdate])> = sets
        .iter()
        .filter(|(t, _)| (5801..=6150).contains(&t.as_millis()))
        .map(|(t, updates)| (t.as_millis(), updates.as_slice()))
        .collect();
    let [(6150, cut)] = stalled.as_slice() else {
        panic!("one set at 6.15 s: {stalled:?}");
    };
    for direction in cut_1_4() {
        assert!(cut.contains(&direction), "{direction:?} in {cut:?}");
    }
    // Its row: its own time, 200 ms late, and every direction its set sent.
    let rows: Vec<_> = rows
        .iter()
        .map(|row| (row.kind, row.at, row.late, row.detail))
        .collect();
    assert_eq!(
        rows,
        [
            (
                EventKind::EudDetach,
                ms(5850),
                Duration::ZERO,
                Detail::Plain
            ),
            (
                EventKind::LinkCut,
                ms(5950),
                ms(200),
                Detail::Medium { links: cut.len() }
            ),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_link_event_done_late_whose_links_a_node_coming_on_set_logs_none_and_takes_nothing_back()
{
    // Node 7 crashes at 1 s and is up again at 5 s; its boot ends at 6 s, during the stall, so
    // it comes on the air at 6.15 s, before the cut that was due at 5.95 s.
    let run = line(
        &[
            walker(9),
            power(1, "crash", 7),
            power(5, "node_up", 7),
            STALL.to_owned(),
            LATE_CUT.to_owned(),
        ]
        .concat(),
    );
    let log = CallLog::with([
        stall(),
        Rule::lasting(Call::BootContainer(node_id(7)), Duration::from_secs(1)),
    ]);
    let (sets, rows) = play_for(&run, &log, 10).await;
    let on = ms(6150);
    // Node 7's links are cut until then, so the medium holds the plan's links from then on.
    assert_each_set_holds_the_links_of_its_time(&run, &sets, on);
    // Node 7's links and the cut, which is in force then, in one set: the cut sends nothing more.
    let at_on: Vec<&[LinkUpdate]> = sets
        .iter()
        .filter(|(t, _)| *t == on)
        .map(|(_, updates)| updates.as_slice())
        .collect();
    let [set] = at_on.as_slice() else {
        panic!("one set at 6.15 s: {at_on:?}");
    };
    for direction in cut_1_4() {
        assert!(set.contains(&direction), "{direction:?} in {set:?}");
    }
    let rows: Vec<_> = rows
        .iter()
        .map(|row| (row.kind, row.at, row.late, row.detail))
        .collect();
    assert_eq!(
        rows,
        [
            (
                EventKind::Crash,
                ms(1000),
                Duration::ZERO,
                Detail::Power {
                    took: Duration::ZERO,
                    off: Some(ms(1000)),
                    on: None,
                }
            ),
            (
                EventKind::EudDetach,
                ms(5850),
                Duration::ZERO,
                Detail::Plain
            ),
            (
                EventKind::NodeUp,
                ms(5000),
                Duration::ZERO,
                Detail::Power {
                    took: ms(1150),
                    off: None,
                    on: Some(on),
                }
            ),
            (
                EventKind::LinkCut,
                ms(5950),
                ms(200),
                Detail::Medium { links: 0 }
            ),
        ]
    );
}

#[test]
fn each_event_done_and_each_jammers_end_has_a_journal_line_that_says_what_its_row_says() {
    // Every kind of row (`Detail`): a link event, a jammer and its end, an EUD event, a
    // placeholder, a radar, and a node's crash and its node_up, which take a while.
    let run = run(&[
        static_node(1, 0.0),
        "eud = { attached = true }\n[nodes.settings]\ngateway.uplink_enabled = true\n".to_owned(),
        static_node(4, 100.0),
        static_node(7, 200.0),
        "[[events]]\nat_s = 1\nkind = \"link_degrade\"\nnodes = [1, 4]\nband = \"mesh24\"\n\
         attenuation_db = 3\n\
         [[events]]\nat_s = 2\nkind = \"jam_band\"\nnode = 4\nband = \"mesh24\"\n\
         interference_dbm = -85\nduration_s = 1\n\
         [[events]]\nat_s = 4\nkind = \"eud_detach\"\nnode = 1\n\
         [[events]]\nat_s = 5\nkind = \"uplink_down\"\nnode = 1\n"
            .to_owned(),
        power(6, "radar", 4),
        power(7, "crash", 7),
        power(9, "node_up", 7),
    ]
    .concat());
    let log = CallLog::with([
        Rule::lasting(Call::CrashContainer(node_id(7)), ms(500)),
        Rule::lasting(Call::BootContainer(node_id(7)), secs(1.0)),
    ]);
    let runtime = fakes::paused_runtime();
    let mut rows = Vec::new();
    let logged = fakes::logged_from(Level::INFO, || {
        rows = runtime.block_on(played_and_logged(&run, &log, 15)).1;
    });
    let lines: Vec<&str> = logged
        .lines()
        .filter_map(|line| line.split_once("  INFO "))
        .map(|(_time, line)| line)
        .filter(|line| line.contains(" skein_sim::testbed::events: "))
        .collect();
    let action = |n: usize| run.events()[n].action;
    let medium = |links| Detail::Medium { links };
    assert_eq!(
        rows,
        [
            EventRow::of(action(0), secs(1.0), Duration::ZERO, medium(2)),
            EventRow::of(action(1), secs(2.0), Duration::ZERO, medium(2)),
            EventRow::jam_end(secs(3.0), node_id(4), Band::Mesh24, Duration::ZERO, 2),
            EventRow::of(action(2), secs(4.0), Duration::ZERO, Detail::Plain),
            EventRow::of(action(3), secs(5.0), Duration::ZERO, Detail::Placeholder),
            EventRow::of(action(4), secs(6.0), Duration::ZERO, Detail::Plain),
            EventRow::of(
                action(5),
                secs(7.0),
                Duration::ZERO,
                Detail::Power {
                    took: ms(500),
                    off: Some(secs(7.0)),
                    on: None
                }
            ),
            EventRow::of(
                action(6),
                secs(9.0),
                Duration::ZERO,
                Detail::Power {
                    took: secs(1.0),
                    off: None,
                    on: Some(secs(10.0))
                }
            ),
        ]
    );
    // As the VM tests `sim-events` and `sim-power` read them.
    assert_eq!(
        lines,
        [
            "event{kind=link_degrade t_s=1.0 link=1–4}: skein_sim::testbed::events: event t_s=1.0 \
             late_ms=0 kind=link_degrade event=link_degrade 1–4 on mesh24 by 3 dB links=2",
            "event{kind=jam_band t_s=2.0 node=4}: skein_sim::testbed::events: event t_s=2.0 \
             late_ms=0 kind=jam_band event=jam_band on node 4, mesh24, at -85 dBm, for 1 s links=2",
            "jam_end{node=4 band=mesh24}: skein_sim::testbed::events: jammer ends t_s=3.0 \
             late_ms=0 kind=jam_band node=4 band=mesh24 links=2",
            "event{kind=eud_detach t_s=4.0 node=1}: skein_sim::testbed::events: event t_s=4.0 \
             late_ms=0 kind=eud_detach event=eud_detach on node 1",
            "event{kind=uplink_down t_s=5.0 node=1}: skein_sim::testbed::events: event t_s=5.0 \
             late_ms=0 kind=uplink_down event=uplink_down on node 1 \
             placeholder=\"the gateways have no WAN until S6.01\"",
            "event{kind=radar t_s=6.0 node=4}: skein_sim::testbed::events: event t_s=6.0 \
             late_ms=0 kind=radar event=radar on node 4 radio=skein-4-mesh5",
            "event{kind=crash t_s=7.0 node=7}: skein_sim::testbed::events: event t_s=7.0 \
             late_ms=0 took_ms=500 off_s=7.0 kind=crash event=crash on node 7",
            "event{kind=node_up t_s=9.0 node=7}: skein_sim::testbed::events: event t_s=9.0 \
             late_ms=0 took_ms=1000 on_s=10.0 kind=node_up event=node_up on node 7",
        ],
        "{logged}"
    );
}

#[tokio::test(start_paused = true)]
async fn an_event_whose_row_cannot_be_written_ends_the_play() {
    let run = line(&power(3, "radar", 4));
    let mut bench = Bench::new(&run, &CallLog::default());
    let mut air = bench.medium();
    let start = Instant::now();
    let mut links = LinkUpdates::new(plan(&run));
    links.changes_at(Duration::ZERO);
    // A disk with no room left: the row's write fails.
    let full = Path::new("/dev/full");
    let mut events = EventLog::on_device(full);
    let failed = play(&mut air, &mut links, bench.targets(), &mut events, start)
        .await
        .expect_err("the play ends");
    assert!(
        matches!(
            &failed,
            PlayError::EventLog(EventLogError::Rows(CsvError::Io { path, source }))
                if path == full && source.kind() == io::ErrorKind::StorageFull
        ),
        "{failed:?}"
    );
    assert_eq!(failed.kind(), "event-log-failed");
    assert_eq!(
        Instant::now() - start,
        Duration::from_secs(3),
        "at the event"
    );
}

#[tokio::test(start_paused = true)]
async fn a_clear_whose_detach_is_refused_ends_the_play_before_its_radios_go() {
    let run = line(&power(5, "crash", 1));
    let log = CallLog::with([Rule::fail(Call::DetachNode(Netns::Node(node_id(1))))]);
    let failed = failure(&run, Bench::new(&run, &log)).await;
    assert!(
        matches!(
            &failed,
            PlayError::Event {
                event,
                source: PortError::Link(LinkError::Netlink(NetlinkError::Refused(_))),
            } if matches!(event.action, Action::Power { node, .. } if node == node_id(1))
        ),
        "{failed:?}"
    );
    assert_eq!(failed.to_string(), "5 s: crash on node 1");
    let calls = log.calls();
    assert!(
        calls.contains(&Call::DetachNode(Netns::Node(node_id(1)))),
        "{calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, Call::DestroyNodeRadios(_) | Call::ClearNode(..))),
        "the radios and the namespace are left to the teardown: {calls:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_power_event_whose_job_fails_ends_the_play_with_it() {
    let run = line(&[power(5, "crash", 1), power(10, "node_up", 1)].concat());
    let log = CallLog::with([Rule::fail(Call::BootContainer(node_id(1)))]);
    let start = Instant::now();
    let bench = Bench::new(&run, &log);
    let failed = failure(&run, bench).await;
    assert_eq!(failed.kind(), "event-failed");
    assert_eq!(failed.to_string(), "10 s: node_up on node 1");
    assert_eq!(Instant::now() - start, Duration::from_secs(10));
}
