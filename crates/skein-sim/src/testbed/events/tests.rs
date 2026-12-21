// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the play on a paused clock: the ticks, each event at its own time and what it acts
//! on, and the failures that end it.

use std::collections::BTreeMap;
use std::io;
use std::pin::pin;

use skein_common::identity::MacAddress;

use super::*;
use crate::scenario::Run;
use crate::testbed::air::tests::{apply, expected, plan};
use crate::testbed::fakes::{Call, FakeLinks, FakeRadar, Recorder, ports, run, still, walker};
use crate::testbed::plan::LinkState;
use crate::testbed::wserver::SnrUpdate;

fn id(n: u8) -> NodeId {
    NodeId::new(n).expect("test node ID")
}

/// An air that records each set with the run's time it came at, or refuses every set.
#[derive(Debug)]
struct RecordingAir {
    start: Instant,
    sets: Vec<(Duration, Vec<SnrUpdate>)>,
    refuse: bool,
}

impl RecordingAir {
    fn new(start: Instant) -> Self {
        Self {
            start,
            sets: Vec::new(),
            refuse: false,
        }
    }
}

impl Air for RecordingAir {
    fn set(
        &mut self,
        updates: &[SnrUpdate],
    ) -> impl std::future::Future<Output = Result<(), PortError>> + Send {
        let result = if self.refuse {
            Err(PortError::Refused(io::Error::other("refused")))
        } else {
            let t = Instant::now().saturating_duration_since(self.start);
            self.sets.push((t, updates.to_vec()));
            Ok(())
        };
        std::future::ready(result)
    }
}

/// The EUD links and the radar of `recorder`, and the namespaces of the EUDs of `euds`.
fn targets(recorder: &Recorder, euds: &[u8]) -> (FakeLinks, FakeRadar, Vec<NetnsFd>) {
    let ports = ports(recorder);
    let namespaces = euds
        .iter()
        .map(|&n| NetnsFd::fake(Netns::Eud(id(n))))
        .collect();
    (ports.links, ports.radar, namespaces)
}

/// Plays `run` from now for `seconds`, with what `recorder` fakes; returns the air.
async fn play_for(run: &Run, recorder: &Recorder, euds: &[u8], seconds: u64) -> RecordingAir {
    let start = Instant::now();
    let mut links = LinkUpdates::new(plan(run));
    links.changes_at(Duration::ZERO);
    let mut air = RecordingAir::new(start);
    let (mut eud_links, mut radar, namespaces) = targets(recorder, euds);
    let targets = Targets {
        links: &mut eud_links,
        radar: &mut radar,
        namespaces: &namespaces,
    };
    tokio::select! {
        result = play(&mut air, &mut links, run.events(), targets, start) => {
            panic!("the play ended: {result:?}");
        }
        () = tokio::time::sleep(Duration::from_secs(seconds)) => {}
    }
    air
}

#[tokio::test(start_paused = true)]
async fn the_links_follow_a_walker_every_tenth_of_a_second() {
    let run = run(&[still(1, 0.0), walker(9)].concat());
    let air = play_for(&run, &Recorder::default(), &[], 30).await;
    assert!(!air.sets.is_empty(), "the walker's links changed in 30 s");
    for (t, updates) in &air.sets {
        assert!(!updates.is_empty(), "only changes are sent");
        assert_eq!(t.as_millis() % 100, 0, "on a tick: {t:?}");
        assert!(*t >= UPDATE_PERIOD, "t = 0 was set before the boot");
    }
}

#[tokio::test(start_paused = true)]
async fn a_still_run_without_events_sends_nothing_after_t_0() {
    let run = run(&[still(1, 0.0), still(4, 150.0)].concat());
    let air = play_for(&run, &Recorder::default(), &[], 60).await;
    assert_eq!(air.sets, []);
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
        still(1, 0.0),
        still(4, 100.0),
        still(7, 200.0),
        events.to_owned(),
    ]
    .concat());
    let air = play_for(&run, &Recorder::default(), &[], 10).await;
    let times: Vec<(u128, usize)> = air
        .sets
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
    for (t, updates) in &air.sets {
        apply(&mut held, updates);
        assert_eq!(held, expected(&plan.at(*t)), "{t:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn eud_events_set_the_euds_end_and_radar_pulses_on_the_nodes_mesh5() {
    let events = "[[events]]\nat_s = 1\nkind = \"eud_detach\"\nnode = 1\n\
                  [[events]]\nat_s = 2\nkind = \"eud_attach\"\nnode = 1\n\
                  [[events]]\nat_s = 3\nkind = \"radar\"\nnode = 4\n\
                  [[events]]\nat_s = 4\nkind = \"uplink_down\"\nnode = 1\n";
    let run = run(&[
        still(1, 0.0),
        "eud = { attached = true }\n[nodes.settings]\ngateway.uplink_enabled = true\n".to_owned(),
        still(4, 100.0),
        events.to_owned(),
    ]
    .concat());
    let recorder = Recorder::default();
    let start = Instant::now();
    let mut links = LinkUpdates::new(plan(&run));
    links.changes_at(Duration::ZERO);
    let mut air = RecordingAir::new(start);
    let (mut eud_links, mut radar, namespaces) = targets(&recorder, &[1]);
    let targets = Targets {
        links: &mut eud_links,
        radar: &mut radar,
        namespaces: &namespaces,
    };
    let mut played = pin!(play(&mut air, &mut links, run.events(), targets, start));
    let eud = Netns::Eud(id(1));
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
                Call::SimulateRadar(Radio::new(id(4), Band::Mesh5)),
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
        assert_eq!(recorder.calls(), calls, "at {until_ms} ms");
    }
    // The uplink's event acts on nothing until S6.01.
    tokio::select! {
        result = &mut played => panic!("the play ended: {result:?}"),
        () = tokio::time::sleep(Duration::from_secs(10)) => {}
    }
    assert_eq!(recorder.calls().len(), 3);
}

/// Plays `run`'s events with `recorder`'s fakes and the EUD namespaces of `euds` until the play
/// fails, which it must within a minute.
async fn failure(run: &Run, recorder: &Recorder, air: &mut RecordingAir, euds: &[u8]) -> PlayError {
    let mut links = LinkUpdates::new(plan(run));
    links.changes_at(Duration::ZERO);
    let (mut eud_links, mut radar, namespaces) = targets(recorder, euds);
    let targets = Targets {
        links: &mut eud_links,
        radar: &mut radar,
        namespaces: &namespaces,
    };
    let start = air.start;
    tokio::select! {
        result = play(air, &mut links, run.events(), targets, start) => match result {
            Err(e) => e,
            Ok(never) => match never {},
        },
        () = tokio::time::sleep(Duration::from_secs(60)) => panic!("the play goes on"),
    }
}

#[tokio::test(start_paused = true)]
async fn the_play_stops_at_the_first_update_or_event_that_fails() {
    let radar = "[[events]]\nat_s = 3\nkind = \"radar\"\nnode = 4\n";
    let still_run = run(&[still(1, 0.0), still(4, 100.0), radar.to_owned()].concat());
    let start = Instant::now();
    let recorder = Recorder::failing([Call::SimulateRadar(Radio::new(id(4), Band::Mesh5))]);
    let failed = failure(&still_run, &recorder, &mut RecordingAir::new(start), &[]).await;
    assert!(
        matches!(
            &failed,
            PlayError::Event { event, source: PortError::Refused(_) }
                if event.action == Action::Radar { node: id(4) }
        ),
        "{failed:?}"
    );
    assert_eq!(Instant::now() - start, Duration::from_secs(3));
    assert_eq!(failed.kind(), "event-failed");
    assert_eq!(failed.to_string(), "3 s: radar on node 4");

    // A link event whose update is refused.
    let cut = "[[events]]\nat_s = 2\nkind = \"link_cut\"\nnodes = [1, 4]\n";
    let cut_run = run(&[still(1, 0.0), still(4, 100.0), cut.to_owned()].concat());
    let mut refusing = RecordingAir {
        refuse: true,
        ..RecordingAir::new(Instant::now())
    };
    let failed = failure(&cut_run, &Recorder::default(), &mut refusing, &[]).await;
    assert!(
        matches!(
            failed,
            PlayError::Event {
                source: PortError::Refused(_),
                ..
            }
        ),
        "{failed:?}"
    );

    // A tick's update refused: a walker's links change within the first ticks.
    let walking = run(&[still(1, 0.0), walker(9)].concat());
    let mut refusing = RecordingAir {
        refuse: true,
        ..RecordingAir::new(Instant::now())
    };
    let failed = failure(&walking, &Recorder::default(), &mut refusing, &[]).await;
    assert!(
        matches!(failed, PlayError::Links(PortError::Refused(_))),
        "{failed:?}"
    );
    assert_eq!(failed.kind(), "links-failed");
}

#[tokio::test(start_paused = true)]
async fn an_eud_event_without_its_euds_namespace_or_a_power_event_ends_the_play() {
    let detach = "[[events]]\nat_s = 1\nkind = \"eud_detach\"\nnode = 1\n";
    let with_eud = run(&[
        still(1, 0.0),
        "eud = { attached = true }\n".to_owned(),
        detach.to_owned(),
    ]
    .concat());
    let failed = failure(
        &with_eud,
        &Recorder::default(),
        &mut RecordingAir::new(Instant::now()),
        &[],
    )
    .await;
    assert!(
        matches!(failed, PlayError::NotInTheTestbed(_)),
        "{failed:?}"
    );
    assert_eq!(failed.kind(), "event-target-missing");

    let crash = "[[events]]\nat_s = 5\nkind = \"crash\"\nnode = 1\n";
    let crashing = run(&[still(1, 0.0), crash.to_owned()].concat());
    assert_eq!(
        not_yet_played(crashing.events()).map(|e| e.action.kind()),
        Some(EventKind::Crash)
    );
    assert_eq!(not_yet_played(with_eud.events()), None);
    let failed = failure(
        &crashing,
        &Recorder::default(),
        &mut RecordingAir::new(Instant::now()),
        &[],
    )
    .await;
    assert!(matches!(failed, PlayError::NotYet(_)), "{failed:?}");
    assert_eq!(
        failed.to_string(),
        "5 s: crash on node 1: the testbed runs a node's power events from S2.09b"
    );
}

#[test]
fn a_jammers_end_comes_before_the_events_of_its_time_and_one_without_an_end_has_none() {
    let events = "[[events]]\nat_s = 1\nkind = \"jam_band\"\nnode = 1\nband = \"mesh24\"\n\
                  interference_dbm = -80\nduration_s = 2\n\
                  [[events]]\nat_s = 3\nkind = \"jam_band\"\nnode = 1\nband = \"mesh24\"\n\
                  interference_dbm = -70\n\
                  [[events]]\nat_s = 3\nkind = \"radar\"\nnode = 4\n";
    let run = run(&[still(1, 0.0), still(4, 100.0), events.to_owned()].concat());
    let cues: Vec<(u64, &str)> = cues(run.events())
        .iter()
        .map(|cue| {
            let what = match cue {
                Cue::Event(event) => event.action.kind().into(),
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
