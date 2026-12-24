// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a session on fake ports: the hold and what ends it, the events, links and traffic it
//! runs, the testbed removed however it ends, and the spans of what its ports log.

use std::future;

use skein_common::identity::NodeId;
use skein_sim_model::link::CUT_SNR;
use skein_sim_model::scenario::EudLink;
use tokio::time::Instant;
use tracing::warn;

use skein_common::regulatory::Band;

use super::*;
use crate::testbed::fakes::{
    Call, CallLog, FakeContainers, FakeLinks, FakeMedium, FakeNamespaces, FakeRadar, FakeRadios,
    FakeRecorder, Rule, event_log, image, logged, ports, run, still,
};
use crate::testbed::netns::{NetnsFd, Placed, PlacedVeth};
use crate::testbed::plan::{LinkState, Netns, Radio, VethEnd};
use crate::testbed::ports::{LinkEvents, Links, Namespaces};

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
            Ending::Stopped {
                after: Duration::from_secs(5),
            },
            Duration::from_secs(5),
        ),
        (
            Some(Duration::ZERO),
            Ending::Stopped {
                after: Duration::ZERO,
            },
            Duration::ZERO,
        ),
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
    let log = CallLog::default();
    let ended = drive(
        &RunLock::fake(),
        &walking(),
        ports(&log),
        FakeRecorder::new(&log),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    assert_eq!(ended, Ending::Elapsed);
    let calls = log.calls();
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
    let log = CallLog::default();
    let fakes = ports(&log);
    let refusing = Ports {
        medium: fakes.medium.refusing_sets_after(1),
        ..fakes
    };
    let result = drive(
        &RunLock::fake(),
        &walking(),
        refusing,
        FakeRecorder::new(&log),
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
    assert_eq!(log.calls().last(), Some(&Call::StopMedium));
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
    let log = CallLog::default();
    let ended = drive(
        &RunLock::fake(),
        &plan,
        ports(&log),
        FakeRecorder::new(&log),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    assert_eq!(ended, Ending::Elapsed);
    let calls = log.calls();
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
    let log = CallLog::default();
    let start = Instant::now();
    drive(
        &RunLock::fake(),
        &plan(),
        ports(&log),
        FakeRecorder::new(&log),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    let calls = log.timed_calls();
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
    let log = CallLog::with([Rule::lasting(Call::StartRecording, Duration::from_secs(5))]);
    let start = Instant::now();
    let ended = drive(
        &RunLock::fake(),
        &plan(),
        ports(&log),
        FakeRecorder::new(&log),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    assert_eq!(ended, Ending::Elapsed);
    let calls = log.timed_calls();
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
    let log = CallLog::default();
    let start = Instant::now();
    let traffic = FakeRecorder::new(&log).failing_after(Duration::from_secs(6));
    let result = drive(
        &RunLock::fake(),
        &plan(),
        ports(&log),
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
    let calls = log.calls();
    let stopped = calls.iter().position(|c| *c == Call::StopRecording);
    let removed = calls
        .iter()
        .position(|c| matches!(c, Call::RemoveContainer(_)));
    assert!(stopped.is_some() && stopped < removed, "{calls:?}");
    assert_eq!(calls.last(), Some(&Call::StopMedium));
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_traffic_cannot_start_removes_its_testbed_at_once() {
    let log = CallLog::with([Rule::fail(Call::StartRecording)]);
    let start = Instant::now();
    let result = drive(
        &RunLock::fake(),
        &plan(),
        ports(&log),
        FakeRecorder::new(&log),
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
    let calls = log.calls();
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
    let log = CallLog::with([Rule::fail(radar)]);
    let start = Instant::now();
    let result = drive(
        &RunLock::fake(),
        &plan,
        ports(&log),
        FakeRecorder::new(&log),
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
    assert_eq!(log.calls().last(), Some(&Call::StopMedium));
}

#[tokio::test(start_paused = true)]
async fn a_run_that_ends_during_a_nodes_boot_removes_all_of_its_testbed() {
    let node = |n: u8| NodeId::new(n).expect("ID");
    let plan = with_events(
        "[[events]]\nat_s = 5\nkind = \"crash\"\nnode = 4\n\
         [[events]]\nat_s = 50\nkind = \"node_up\"\nnode = 4\n",
    );
    // The setup's boot, at once; node 4's boot after its crash, longer than the run.
    let log =
        CallLog::with([
            Rule::lasting(Call::BootContainer(node(4)), Duration::from_secs(3600)).nth(2),
        ]);
    let ended = drive(
        &RunLock::fake(),
        &plan,
        ports(&log),
        FakeRecorder::new(&log),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    assert_eq!(ended, Ending::Elapsed);
    let calls = log.calls();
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
    let log = CallLog::default();
    let ports = ports(&log);
    let medium = ports.medium.clone();
    drive(
        &RunLock::fake(),
        &plan,
        ports,
        FakeRecorder::new(&log),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await
    .expect("run");
    // The four directions, both bands, set once, before the boot; the cue at t = 0 finds
    // nothing left to set.
    let updates = medium.updates();
    assert_eq!(updates.len(), 4, "{updates:?}");
    assert!(updates.iter().all(|u| u.snr == CUT_SNR), "{updates:?}");
    let sets: Vec<Call> = log
        .calls()
        .into_iter()
        .filter(|call| matches!(call, Call::SetLinks(_)))
        .collect();
    assert_eq!(sets, [Call::SetLinks(4)]);
}

#[tokio::test(start_paused = true)]
async fn a_run_removes_its_testbed_however_the_hold_ends() {
    let stopped = Ending::Stopped {
        after: Duration::ZERO,
    };
    for (stop, ending) in [(None, Ending::Elapsed), (Some(()), stopped)] {
        let log = CallLog::default();
        let stop = async move {
            match stop {
                Some(()) => {}
                None => future::pending().await,
            }
        };
        let ended = drive(
            &RunLock::fake(),
            &plan(),
            ports(&log),
            FakeRecorder::new(&log),
            event_log(),
            MINUTE,
            stop,
        )
        .await
        .expect("run");
        assert_eq!(ended, ending);
        assert_eq!(log.calls().last(), Some(&Call::StopMedium));
    }
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_medium_stops_fails_and_removes_its_testbed() {
    let log = CallLog::default();
    let ports = ports(&log);
    let medium = ports.medium.clone();
    let medium_dies = async move {
        tokio::time::sleep(Duration::from_secs(10)).await;
        medium.stop_by_itself();
        future::pending::<()>().await;
    };
    let start = Instant::now();
    let (lock, plan) = (RunLock::fake(), plan());
    let result = tokio::select! {
        result = drive(&lock, &plan, ports, FakeRecorder::new(&log),
        event_log(), MINUTE, future::pending()) => result,
        () = medium_dies => unreachable!("stops the medium, then waits forever"),
    };
    assert!(
        matches!(result, Err(RunError::MediumStopped { teardown: None })),
        "{result:?}"
    );
    assert_eq!(start.elapsed(), Duration::from_secs(10));
    let calls = log.calls();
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
async fn a_run_whose_node_cannot_boot_again_fails_and_removes_its_testbed() {
    let node = NodeId::new(4).expect("ID");
    let plan = with_events(
        "[[events]]\nat_s = 5\nkind = \"crash\"\nnode = 4\n\
         [[events]]\nat_s = 20\nkind = \"node_up\"\nnode = 4\n",
    );
    // The setup's boot of node 4 goes; the one after its crash fails.
    let log = CallLog::with([Rule::fail(Call::BootContainer(node)).nth(2)]);
    let start = Instant::now();
    let result = drive(
        &RunLock::fake(),
        &plan,
        ports(&log),
        FakeRecorder::new(&log),
        event_log(),
        MINUTE,
        future::pending(),
    )
    .await;
    let Err(error @ RunError::Play { teardown: None, .. }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(error.kind(), "event-failed");
    assert_eq!(start.elapsed(), Duration::from_secs(20));
    let calls = log.calls();
    let boots = calls.iter().filter(|&&c| c == Call::BootContainer(node));
    assert_eq!(boots.count(), 2, "{calls:?}");
    assert_eq!(calls.last(), Some(&Call::StopMedium));
}

#[tokio::test(start_paused = true)]
async fn a_testbed_that_cannot_be_built_is_not_held() {
    for failing in [
        Call::StartMedium(2),
        Call::AddEudLink(NodeId::new(3).expect("ID")),
        Call::PrepareContainer(NodeId::new(3).expect("ID")),
        Call::BootContainer(NodeId::new(3).expect("ID")),
    ] {
        let log = CallLog::with([Rule::fail(failing)]);
        let start = Instant::now();
        let result = drive(
            &RunLock::fake(),
            &plan(),
            ports(&log),
            FakeRecorder::new(&log),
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

/// A port that warns as it acts, as an adapter warns of what it could not undo.
#[derive(Debug)]
struct Warning<T>(T);

impl Namespaces for Warning<FakeNamespaces> {
    fn add(&mut self, netns: Netns) -> impl Future<Output = Result<NetnsFd, PortError>> + Send {
        let added = self.0.add(netns);
        async move {
            warn!("making a namespace");
            added.await
        }
    }

    fn delete(&mut self, netns: NetnsFd) -> impl Future<Output = Result<(), PortError>> + Send {
        let deleted = self.0.delete(netns);
        async move {
            warn!("removing a namespace");
            deleted.await
        }
    }
}

impl Links for Warning<FakeLinks> {
    fn add_eud_link(
        &self,
        link: PlacedVeth<'_>,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        self.0.add_eud_link(link)
    }
}

impl LinkEvents for Warning<FakeLinks> {
    fn set_state(
        &self,
        end: Placed<'_, VethEnd>,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        self.0.set_state(end)
    }

    fn clear_node(
        &self,
        node: Placed<'_, &NodeBed>,
    ) -> impl Future<Output = Result<(), PortError>> + Send {
        let cleared = self.0.clear_node(node);
        async move {
            warn!("clearing a node");
            cleared.await
        }
    }
}

/// The fakes, whose namespaces and links warn.
#[derive(Debug)]
enum Warns {}

impl PortSet for Warns {
    type Radios = FakeRadios;
    type Namespaces = Warning<FakeNamespaces>;
    type Links = Warning<FakeLinks>;
    type Medium = FakeMedium;
    type Containers = FakeContainers;
    type Radar = FakeRadar;
}

#[test]
fn what_a_port_logs_names_the_phase_the_node_or_the_event_and_the_step() {
    let plan = with_events("[[events]]\nat_s = 5\nkind = \"crash\"\nnode = 4\n");
    let log = CallLog::default();
    let fakes = ports(&log);
    let warning = Ports::<Warns> {
        radios: fakes.radios,
        namespaces: Warning(fakes.namespaces),
        links: Warning(fakes.links),
        medium: fakes.medium,
        containers: fakes.containers,
        radar: fakes.radar,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("runtime");
    let lines = logged(|| {
        let run = async {
            let ten_seconds = Duration::from_secs(10);
            let recorder = FakeRecorder::new(&log);
            let stop = future::pending();
            drive(
                &RunLock::fake(),
                &plan,
                warning,
                recorder,
                event_log(),
                ten_seconds,
                stop,
            )
            .await
        };
        assert_eq!(runtime.block_on(run).expect("run"), Ending::Elapsed);
    });
    for context in [
        "up{nodes=2}:node{node=1}:step{kind=add-namespace netns=skein-1}: ",
        "up{nodes=2}:node{node=1}:step{kind=add-namespace netns=skein-1-eud}: ",
        "up{nodes=2}:node{node=4}:step{kind=add-namespace netns=skein-4}: ",
        "hold:event{kind=crash t_s=5.0 node=4}:step{kind=clear}: ",
        "down:step{kind=remove-namespace netns=skein-1}: ",
    ] {
        assert!(lines.contains(context), "{context} in:\n{lines}");
    }
}
