// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a session on fake ports: the hold and what ends it, the events, links and traffic it
//! runs, and the testbed removed however it ends.

use std::future;

use skein_common::identity::NodeId;
use skein_sim_model::link::CUT_SNR;
use skein_sim_model::scenario::EudLink;
use tokio::time::Instant;

use skein_common::regulatory::Band;

use super::*;
use crate::testbed::fakes::{Call, Recorder, event_log, fake_recorder, image, ports, run, still};
use crate::testbed::plan::{LinkState, Netns, Radio};

const MINUTE: Duration = Duration::from_secs(60);

fn plan() -> Plan {
    Plan::of_nodes([(NodeId::new(3).expect("ID"), Some(EudLink::Attached))])
}

#[tokio::test(start_paused = true)]
async fn the_hold_lasts_the_duration_unless_told_to_stop_and_a_stop_before_it_ends_it_at_once() {
    for (stop_after, ending, lasted) in [
        (None, Ending::Elapsed, MINUTE),
        (
            Some(Duration::from_secs(5)),
            Ending::Stopped,
            Duration::from_secs(5),
        ),
        (Some(Duration::ZERO), Ending::Stopped, Duration::ZERO),
    ] {
        let (_alarm, mut medium) = MediumWatch::new();
        let start = Instant::now();
        let stop = async move {
            match stop_after {
                Some(after) => tokio::time::sleep(after).await,
                None => future::pending().await,
            }
        };
        let held = hold(start, MINUTE, stop, &mut medium, future::pending()).await;
        assert!(
            matches!(held, Held::Ended(e) if e == ending),
            "stop after {stop_after:?}: {held:?}"
        );
        assert_eq!(start.elapsed(), lasted, "stop after {stop_after:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_hold_ends_when_the_medium_stops() {
    let (alarm, mut medium) = MediumWatch::new();
    let start = Instant::now();
    let ring = async move {
        tokio::time::sleep(Duration::from_secs(7)).await;
        alarm.ring();
        future::pending::<()>().await;
    };
    let ending = tokio::select! {
        ending = hold(start, MINUTE, future::pending(), &mut medium, future::pending()) => ending,
        () = ring => unreachable!("rings, then waits forever"),
    };
    assert!(matches!(ending, Held::MediumStopped), "{ending:?}");
    assert_eq!(start.elapsed(), Duration::from_secs(7));
}

#[tokio::test(start_paused = true)]
async fn the_hold_ends_when_the_links_cannot_follow() {
    let (_alarm, mut medium) = MediumWatch::new();
    let start = Instant::now();
    let links = async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        Err(PlayError::Links(PortError::Refused(std::io::Error::other(
            "refused",
        ))))
    };
    let held = hold(start, MINUTE, future::pending(), &mut medium, links).await;
    assert!(
        matches!(
            held,
            Held::PlayFailed(PlayError::Links(PortError::Refused(_)))
        ),
        "{held:?}"
    );
    assert_eq!(start.elapsed(), Duration::from_secs(3));
}

/// Node 1 stands still, node 9 walks around it at 30–60 km/h without pauses.
fn walking() -> Plan {
    let run = run(
        "[[nodes]]\nid = 1\ntrajectory = { kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }\n\
         [[nodes]]\nid = 9\ntrajectory = { kind = \"random_waypoint\", pos = [50.0, 0.0], \
         height_m = 1.5, area = { min = [0.0, 0.0], max = [400.0, 400.0] }, \
         speed_kmh = [30.0, 60.0], pause_s = [0.0, 0.0] }\n",
    );
    Plan::of_run(&run, &image())
}

#[tokio::test(start_paused = true)]
async fn a_run_keeps_the_links_following_the_nodes_once_the_containers_booted() {
    let recorder = Recorder::default();
    let ended = drive(
        &RunLock::fake(),
        &walking(),
        ports(&recorder),
        fake_recorder(&recorder),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    assert_eq!(ended, Ending::Elapsed);
    let calls = recorder.calls();
    let sets: Vec<usize> = calls
        .iter()
        .enumerate()
        .filter_map(|(i, call)| matches!(call, Call::SetLinks(_)).then_some(i))
        .collect();
    let booted = calls
        .iter()
        .rposition(|call| matches!(call, Call::BootContainer(_)))
        .expect("booted");
    // Every link at t = 0 before the boot, then the walker's as it walks.
    assert_eq!(calls[sets[0]], Call::SetLinks(4));
    assert!(sets[0] < booted, "{calls:?}");
    assert!(sets.len() > 2, "the walker's links follow it: {calls:?}");
    assert!(sets[1..].iter().all(|&i| i > booted), "{calls:?}");
    assert_eq!(calls.last(), Some(&Call::StopMedium));
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_links_cannot_follow_fails_and_removes_its_testbed() {
    let recorder = Recorder::default().refusing_sets_after(1);
    let result = drive(
        &RunLock::fake(),
        &walking(),
        ports(&recorder),
        fake_recorder(&recorder),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await;
    let Err(RunError::Play {
        source,
        teardown: None,
    }) = result
    else {
        panic!("{result:?}");
    };
    assert!(
        matches!(*source, PlayError::Links(PortError::Refused(_))),
        "{source:?}"
    );
    assert_eq!(recorder.calls().last(), Some(&Call::StopMedium));
}

/// Nodes 1, with an EUD, and 4, 100 m apart, and `events`.
fn with_events(events: &str) -> Plan {
    let run = run(&format!(
        "{}eud = {{ attached = true }}\n{}{events}",
        still(1, 0.0),
        still(4, 100.0)
    ));
    Plan::of_run(&run, &image())
}

#[tokio::test(start_paused = true)]
async fn a_run_plays_its_events_once_the_containers_booted() {
    let plan = with_events(
        "[[events]]\nat_s = 5\nkind = \"eud_detach\"\nnode = 1\n\
         [[events]]\nat_s = 6\nkind = \"radar\"\nnode = 4\n\
         [[events]]\nat_s = 7\nkind = \"link_cut\"\nnodes = [1, 4]\n",
    );
    let recorder = Recorder::default();
    let ended = drive(
        &RunLock::fake(),
        &plan,
        ports(&recorder),
        fake_recorder(&recorder),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    assert_eq!(ended, Ending::Elapsed);
    let calls = recorder.calls();
    let booted = calls
        .iter()
        .rposition(|call| matches!(call, Call::BootContainer(_)))
        .expect("booted");
    let node = |n: u8| NodeId::new(n).expect("ID");
    let played: Vec<Call> = calls[booted + 1..]
        .iter()
        .copied()
        .take_while(|call| !matches!(call, Call::RemoveContainer(_)))
        .collect();
    assert_eq!(
        played,
        [
            // The traffic runs from t = 0 until the testbed is removed.
            Call::StartRecording,
            Call::SetLinkState(Netns::Eud(node(1)), LinkState::Down),
            Call::SimulateRadar(Radio::new(node(4), Band::Mesh5)),
            // The cut, both directions on both bands.
            Call::SetLinks(4),
            Call::StopRecording,
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn the_traffic_starts_at_t_0_and_stops_at_the_end_before_the_testbed_is_removed() {
    let recorder = Recorder::default();
    let start = Instant::now();
    drive(
        &RunLock::fake(),
        &plan(),
        ports(&recorder),
        fake_recorder(&recorder),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    let calls = recorder.timed_calls();
    let at = |wanted: Call| {
        calls
            .iter()
            .position(|&(_, call)| call == wanted)
            .unwrap_or_else(|| panic!("{wanted:?} in {calls:?}"))
    };
    let (started, stopped) = (at(Call::StartRecording), at(Call::StopRecording));
    let booted = at(Call::BootContainer(NodeId::new(3).expect("ID")));
    let removed = at(Call::RemoveContainer(NodeId::new(3).expect("ID")));
    assert!(
        booted < started && started < stopped && stopped < removed,
        "{calls:?}"
    );
    assert_eq!(calls[started].0, start, "at t = 0");
    assert_eq!(calls[stopped].0, start + MINUTE, "at the end");
}

#[tokio::test(start_paused = true)]
async fn a_recorder_slow_to_start_does_not_lengthen_the_hold() {
    let recorder = Recorder::default();
    let start = Instant::now();
    let ended = drive(
        &RunLock::fake(),
        &plan(),
        ports(&recorder),
        fake_recorder(&recorder).slow_to_start(Duration::from_secs(5)),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    assert_eq!(ended, Ending::Elapsed);
    let calls = recorder.timed_calls();
    let stopped = calls
        .iter()
        .find(|&&(_, call)| call == Call::StopRecording)
        .unwrap_or_else(|| panic!("stopped in {calls:?}"));
    // The duration counts from t = 0, when the recorder is told to start (ADR-105 item 4).
    assert_eq!(stopped.0, start + MINUTE, "{calls:?}");
}

#[test]
fn a_recorder_that_fails_to_stop_is_reported_before_an_event_log_that_fails_to_close() {
    let recorder = || Err(PlayError::Links(PortError::NoReply));
    let log = || Err(EventLogError::WriterGone);
    for (case, stopped, closed, expected) in [
        ("both fine", Ok(()), Ok(()), None),
        ("the recorder", recorder(), Ok(()), Some("links-failed")),
        ("the log", Ok(()), log(), Some("event-log-failed")),
        ("both", recorder(), log(), Some("links-failed")),
    ] {
        let reported = stopped_and_closed(stopped, closed).err();
        assert_eq!(reported.as_ref().map(PlayError::kind), expected, "{case}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_traffic_fails_ends_with_it_and_stops_it_before_removing_its_testbed() {
    let recorder = Recorder::default();
    let start = Instant::now();
    let traffic = fake_recorder(&recorder).failing_after(Duration::from_secs(6));
    let result = drive(
        &RunLock::fake(),
        &plan(),
        ports(&recorder),
        traffic,
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await;
    let Err(error @ RunError::Play { teardown: None, .. }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(error.kind(), "traffic-failed");
    assert_eq!(start.elapsed(), Duration::from_secs(6));
    let calls = recorder.calls();
    let stopped = calls.iter().position(|c| *c == Call::StopRecording);
    let removed = calls
        .iter()
        .position(|c| matches!(c, Call::RemoveContainer(_)));
    assert!(stopped.is_some() && stopped < removed, "{calls:?}");
    assert_eq!(calls.last(), Some(&Call::StopMedium));
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_traffic_cannot_start_removes_its_testbed_at_once() {
    let recorder = Recorder::failing([Call::StartRecording]);
    let start = Instant::now();
    let result = drive(
        &RunLock::fake(),
        &plan(),
        ports(&recorder),
        fake_recorder(&recorder),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await;
    let Err(error @ RunError::Play { teardown: None, .. }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(error.kind(), "traffic-failed");
    assert_eq!(start.elapsed(), Duration::ZERO);
    let calls = recorder.calls();
    assert!(
        !calls.contains(&Call::StopRecording),
        "never running: {calls:?}"
    );
    assert_eq!(calls.last(), Some(&Call::StopMedium));
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_event_fails_ends_with_it_and_removes_its_testbed() {
    let plan = with_events("[[events]]\nat_s = 6\nkind = \"radar\"\nnode = 4\n");
    let radar = Call::SimulateRadar(Radio::new(NodeId::new(4).expect("ID"), Band::Mesh5));
    let recorder = Recorder::failing([radar]);
    let start = Instant::now();
    let result = drive(
        &RunLock::fake(),
        &plan,
        ports(&recorder),
        fake_recorder(&recorder),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await;
    let Err(error @ RunError::Play { teardown: None, .. }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(error.kind(), "event-failed");
    assert_eq!(start.elapsed(), Duration::from_secs(6));
    assert_eq!(recorder.calls().last(), Some(&Call::StopMedium));
}

#[tokio::test(start_paused = true)]
async fn a_run_that_ends_during_a_nodes_boot_removes_all_of_its_testbed() {
    let node = |n: u8| NodeId::new(n).expect("ID");
    let plan = with_events(
        "[[events]]\nat_s = 5\nkind = \"crash\"\nnode = 4\n\
         [[events]]\nat_s = 50\nkind = \"node_up\"\nnode = 4\n",
    );
    // The setup's boot, at once; node 4's boot after its crash, longer than the run.
    let recorder =
        Recorder::default().lasting([(Call::BootContainer(node(4)), Duration::from_secs(3600))]);
    let ended = drive(
        &RunLock::fake(),
        &plan,
        ports(&recorder),
        fake_recorder(&recorder),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    assert_eq!(ended, Ending::Elapsed);
    let calls = recorder.calls();
    let boot = calls
        .iter()
        .rposition(|call| *call == Call::BootContainer(node(4)))
        .expect("booting");
    // The traffic stops first: its sockets are in the testbed's namespaces.
    assert_eq!(calls.get(boot + 1), Some(&Call::StopRecording), "{calls:?}");
    let mut removal = calls[boot + 2..].to_vec();
    // The containers are removed at once, in no set order.
    removal[..2].sort_by_key(|call| {
        let Call::RemoveContainer(n) = call else {
            panic!("not a container's removal: {call:?}");
        };
        *n
    });
    assert_eq!(
        removal,
        [
            Call::RemoveContainer(node(1)),
            Call::RemoveContainer(node(4)),
            Call::DestroyRadios,
            Call::DeleteNamespace(Netns::Node(node(4))),
            Call::DeleteNamespace(Netns::Eud(node(1))),
            Call::DeleteNamespace(Netns::Node(node(1))),
            Call::StopMedium,
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_link_cut_at_t_0_is_cut_in_the_links_set_before_the_boot() {
    let plan = with_events("[[events]]\nat_s = 0\nkind = \"link_cut\"\nnodes = [1, 4]\n");
    let recorder = Recorder::default();
    drive(
        &RunLock::fake(),
        &plan,
        ports(&recorder),
        fake_recorder(&recorder),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    // The four directions, both bands, set once, before the boot; the cue at t = 0 finds
    // nothing left to set.
    let updates = recorder.updates();
    assert_eq!(updates.len(), 4, "{updates:?}");
    assert!(updates.iter().all(|u| u.snr == CUT_SNR), "{updates:?}");
    let sets: Vec<Call> = recorder
        .calls()
        .into_iter()
        .filter(|call| matches!(call, Call::SetLinks(_)))
        .collect();
    assert_eq!(sets, [Call::SetLinks(4)]);
}

#[tokio::test(start_paused = true)]
async fn a_run_removes_its_testbed_however_the_hold_ends() {
    for (stop, ending) in [(None, Ending::Elapsed), (Some(()), Ending::Stopped)] {
        let recorder = Recorder::default();
        let stop = async move {
            match stop {
                Some(()) => {}
                None => future::pending().await,
            }
        };
        let ended = drive(
            &RunLock::fake(),
            &plan(),
            ports(&recorder),
            fake_recorder(&recorder),
            event_log(),
            MINUTE,
            stop,
        )
        .await
        .expect("run");
        assert_eq!(ended, ending);
        assert_eq!(recorder.calls().last(), Some(&Call::StopMedium));
    }
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_medium_stops_fails_and_removes_its_testbed() {
    let recorder = Recorder::default();
    let medium_dies = {
        let recorder = recorder.clone();
        async move {
            tokio::time::sleep(Duration::from_secs(10)).await;
            recorder.stop_medium();
            future::pending::<()>().await;
        }
    };
    let start = Instant::now();
    let (lock, plan) = (RunLock::fake(), plan());
    let result = tokio::select! {
        result = drive(&lock, &plan, ports(&recorder), fake_recorder(&recorder),
        event_log(), MINUTE, future::pending()) => result,
        () = medium_dies => unreachable!("stops the medium, then waits forever"),
    };
    assert!(
        matches!(result, Err(RunError::MediumStopped { teardown: None })),
        "{result:?}"
    );
    assert_eq!(start.elapsed(), Duration::from_secs(10));
    let calls = recorder.calls();
    let removal = &calls[calls.len().saturating_sub(5)..];
    assert_eq!(
        removal,
        [
            Call::RemoveContainer(NodeId::new(3).expect("ID")),
            Call::DestroyRadios,
            Call::DeleteNamespace(Netns::Eud(NodeId::new(3).expect("ID"))),
            Call::DeleteNamespace(Netns::Node(NodeId::new(3).expect("ID"))),
            Call::StopMedium,
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_testbed_that_cannot_be_built_is_not_held() {
    for failing in [
        Call::StartMedium(2),
        Call::AddEudLink(NodeId::new(3).expect("ID")),
        Call::PrepareContainer(NodeId::new(3).expect("ID")),
        Call::BootContainer(NodeId::new(3).expect("ID")),
    ] {
        let recorder = Recorder::failing([failing]);
        let start = Instant::now();
        let result = drive(
            &RunLock::fake(),
            &plan(),
            ports(&recorder),
            fake_recorder(&recorder),
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await;
        assert!(
            matches!(result, Err(RunError::Setup(_))),
            "{failing:?}: {result:?}"
        );
        assert_eq!(start.elapsed(), Duration::ZERO, "{failing:?}");
    }
}
