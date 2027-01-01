// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a session on fake ports: the hold and what ends it, the run's t = 0 it records, the
//! events, links and traffic it runs, the testbed removed however it ends, and the spans of what
//! its ports log.

use std::fs;
use std::future;
use std::path::Path;

use rstest::rstest;
use skein_common::radio::Band;
use skein_common::testing::node_id;
use skein_sim_model::link::CUT_SNR;
use skein_sim_model::scenario::{EudLink, ImageConfig, Scenario};
use skein_sim_model::testing::static_node;
use tokio::time::Instant;
use tracing::warn;

use super::*;
use crate::output::OutputError;
use crate::testbed::air::tests::snrs;
use crate::testbed::csv::CsvError;
use crate::testbed::fakes::{
    Call, CallLog, FakeContainers, FakeLinks, FakeMedium, FakeNamespaces, FakeRadar, FakeRadios,
    FakeRecorder, Fakes, Rule, event_log, logged, paused_runtime, ports, run, walker,
};
use crate::testbed::plan::{LinkState, Netns, Radio, VethEnd};
use crate::testbed::ports::{
    LinkError, LinkEvents, Links, MediumError, Namespaces, NetnsError, NetnsFd, NewNetns, Placed,
    PlacedVeth,
};
use crate::testbed::wserver::WserverError;

const MINUTE: Duration = Duration::from_secs(60);

fn plan() -> Plan {
    Plan::of_nodes([(node_id(3), Some(EudLink::Attached))])
}

/// The run's t = 0 in UTC, as the tests' wall clock reads it.
fn t0() -> Timestamp {
    "2026-12-30T10:15:30.125Z".parse().expect("a time")
}

/// A run's directory under `tmp`, of a scenario of its own: the session writes only its t = 0
/// there.
fn run_dir(tmp: &Path) -> RunDir {
    let text = format!(
        "name = \"test\"\nduration_s = 60\nseed = 3\n{}",
        static_node(1, 0.0)
    );
    let scenario = Scenario::from_text(&text).unwrap_or_else(|e| panic!("{e}"));
    RunDir::create(tmp.join("run"), &scenario, scenario.default_run()).expect("made")
}

/// What the session writes itself: the run's t = 0 into `dir`, by the tests' wall clock, and the
/// events into `events`.
fn files(dir: RunDir, events: EventLog) -> RunFiles {
    RunFiles {
        dir,
        wall_clock: t0,
        events,
    }
}

/// A [`drive`] of a plan under a fake lock, into an event log whose rows go nowhere: on the fake
/// ports, recorded by the fake recorder, for a minute and without a stop, unless a test says
/// otherwise. [`Self::run`] drives it.
#[must_use = "a drive does nothing until run"]
struct Drive<'a, P: PortSet = Fakes, T = FakeRecorder, S = future::Pending<()>> {
    plan: &'a Plan,
    ports: Ports<P>,
    recorder: T,
    duration: Duration,
    stop: S,
}

impl<'a> Drive<'a> {
    /// A drive of `plan` on fakes whose calls go into `log`.
    fn new(plan: &'a Plan, log: &CallLog) -> Self {
        Self {
            plan,
            ports: ports(log),
            recorder: FakeRecorder::new(log),
            duration: MINUTE,
            stop: future::pending(),
        }
    }
}

impl<'a, P: PortSet, T, S> Drive<'a, P, T, S> {
    /// The same, on `ports`.
    fn ports<Q: PortSet>(self, ports: Ports<Q>) -> Drive<'a, Q, T, S> {
        Drive {
            plan: self.plan,
            ports,
            recorder: self.recorder,
            duration: self.duration,
            stop: self.stop,
        }
    }

    /// The same, recorded by `recorder`.
    fn recorder<U>(self, recorder: U) -> Drive<'a, P, U, S> {
        Drive {
            plan: self.plan,
            ports: self.ports,
            recorder,
            duration: self.duration,
            stop: self.stop,
        }
    }

    /// The same, for `duration`.
    fn duration(self, duration: Duration) -> Self {
        Self { duration, ..self }
    }

    /// The same, stopped once `stop` completes.
    fn stop<F>(self, stop: F) -> Drive<'a, P, T, F> {
        Drive {
            plan: self.plan,
            ports: self.ports,
            recorder: self.recorder,
            duration: self.duration,
            stop,
        }
    }

    /// Drives the plan; the event log's reader is spawned on the runtime that polls it. The run's
    /// t = 0 goes into a directory of its own, which goes with the drive.
    async fn run(self) -> Result<RunEnding, RunError>
    where
        T: Recorder,
        S: Future<Output = ()>,
    {
        let tmp = tempfile::tempdir().expect("a directory");
        self.run_into(run_dir(tmp.path())).await
    }

    /// The same, with the run's t = 0 going into `dir`.
    async fn run_into(self, dir: RunDir) -> Result<RunEnding, RunError>
    where
        T: Recorder,
        S: Future<Output = ()>,
    {
        let mut lock = RunLock::fake();
        drive(
            &mut lock,
            self.plan,
            self.ports,
            self.recorder,
            files(dir, event_log()),
            self.duration,
            self.stop,
        )
        .await
    }
}

#[rstest]
#[case::no_stop(None, RunEnding::Elapsed, MINUTE)]
#[case::a_stop_after_5_s(
    Some(Duration::from_secs(5)),
    RunEnding::Stopped {
        after: Duration::from_secs(5),
    },
    Duration::from_secs(5)
)]
#[case::a_stop_at_once(
    Some(Duration::ZERO),
    RunEnding::Stopped {
        after: Duration::ZERO,
    },
    Duration::ZERO
)]
#[tokio::test(start_paused = true)]
async fn the_hold_lasts_the_duration_unless_told_to_stop_and_a_stop_before_it_ends_it_at_once(
    #[case] stop_after: Option<Duration>,
    #[case] ending: RunEnding,
    #[case] lasted: Duration,
) {
    let (_alarm, medium) = MediumWatch::new();
    let start = Instant::now();
    let stop = async move {
        match stop_after {
            Some(after) => tokio::time::sleep(after).await,
            None => future::pending().await,
        }
    };
    let held = hold(start, MINUTE, stop, &medium, future::pending()).await;
    assert!(matches!(held, Held::Ended(e) if e == ending), "{held:?}");
    assert_eq!(start.elapsed(), lasted);
}

#[tokio::test(start_paused = true)]
async fn the_hold_ends_when_the_medium_stops() {
    let (alarm, medium) = MediumWatch::new();
    let start = Instant::now();
    let ring = async move {
        tokio::time::sleep(Duration::from_secs(7)).await;
        alarm.ring();
        future::pending::<()>().await;
    };
    let ending = tokio::select! {
        ending = hold(start, MINUTE, future::pending(), &medium, future::pending()) => ending,
        () = ring => unreachable!("rings, then waits forever"),
    };
    assert!(matches!(ending, Held::MediumStopped), "{ending:?}");
    assert_eq!(start.elapsed(), Duration::from_secs(7));
}

#[tokio::test(start_paused = true)]
async fn the_hold_ends_when_the_links_cannot_follow() {
    let (_alarm, medium) = MediumWatch::new();
    let start = Instant::now();
    let links = async {
        tokio::time::sleep(Duration::from_secs(3)).await;
        Err(PlayError::Links(WserverError::StationNotFound.into()))
    };
    let held = hold(start, MINUTE, future::pending(), &medium, links).await;
    assert!(
        matches!(
            held,
            Held::PlayFailed(PlayError::Links(MediumError::Wserver(
                WserverError::StationNotFound
            )))
        ),
        "{held:?}"
    );
    assert_eq!(start.elapsed(), Duration::from_secs(3));
}

/// Node 1 stands still, node 9 walks around it at 30–60 km/h without pauses.
fn walking() -> Plan {
    let run = run(&[static_node(1, 0.0), walker(9)].concat());
    Plan::of_run(&run, &ImageConfig::reference())
}

#[tokio::test(start_paused = true)]
async fn a_run_keeps_the_links_following_the_nodes_once_the_containers_booted() {
    let log = CallLog::default();
    let ended = Drive::new(&walking(), &log).run().await.expect("run");
    assert_eq!(ended, RunEnding::Elapsed);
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
    let result = Drive::new(&walking(), &log).ports(refusing).run().await;
    let Err(RunError::Play {
        source,
        teardown: None,
    }) = result
    else {
        panic!("{result:?}");
    };
    assert!(
        matches!(
            *source,
            PlayError::Links(MediumError::Wserver(WserverError::StationNotFound))
        ),
        "{source:?}"
    );
    assert_eq!(log.calls().last(), Some(&Call::StopMedium));
}

/// Nodes 1, with an EUD, and 4, 100 m apart, and `events`.
fn with_events(events: &str) -> Plan {
    let run = run(&format!(
        "{}eud = {{ attached = true }}\n{}{events}",
        static_node(1, 0.0),
        static_node(4, 100.0)
    ));
    Plan::of_run(&run, &ImageConfig::reference())
}

#[tokio::test(start_paused = true)]
async fn a_run_plays_its_events_once_the_containers_booted() {
    let plan = with_events(
        "[[events]]\nat_s = 5\nkind = \"eud_detach\"\nnode = 1\n\
         [[events]]\nat_s = 6\nkind = \"radar\"\nnode = 4\n\
         [[events]]\nat_s = 7\nkind = \"link_cut\"\nnodes = [1, 4]\n",
    );
    let log = CallLog::default();
    let ended = Drive::new(&plan, &log).run().await.expect("run");
    assert_eq!(ended, RunEnding::Elapsed);
    let calls = log.calls();
    let booted = calls
        .iter()
        .rposition(|call| matches!(call, Call::BootContainer(_)))
        .expect("booted");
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
            Call::SetLinkState(Netns::Eud(node_id(1)), LinkState::Down),
            Call::SimulateRadar(Radio::new(node_id(4), Band::Mesh5)),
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
    Drive::new(&plan(), &log).run().await.expect("run");
    let calls = log.timed_calls();
    let at = |wanted: Call| {
        calls
            .iter()
            .position(|&(_, call)| call == wanted)
            .unwrap_or_else(|| panic!("{wanted:?} in {calls:?}"))
    };
    let (started, stopped) = (at(Call::StartRecording), at(Call::StopRecording));
    let booted = at(Call::BootContainer(node_id(3)));
    let removed = at(Call::RemoveContainer(node_id(3)));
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
    let ended = Drive::new(&plan(), &log).run().await.expect("run");
    assert_eq!(ended, RunEnding::Elapsed);
    let calls = log.timed_calls();
    let stopped = calls
        .iter()
        .find(|&&(_, call)| call == Call::StopRecording)
        .unwrap_or_else(|| panic!("stopped in {calls:?}"));
    // The duration counts from t = 0, when the recorder is told to start (ADR-105 item 4).
    assert_eq!(stopped.0, start + MINUTE, "{calls:?}");
}

/// A recorder's failure to stop.
fn recorder_failure() -> Result<(), PlayError> {
    Err(PlayError::Links(WserverError::StationNotFound.into()))
}

/// An event log's failure to close.
fn log_failure() -> Result<(), EventLogError> {
    Err(EventLogError::Rows(CsvError::Io {
        path: "events.csv".into(),
        source: std::io::Error::other("full"),
    }))
}

#[rstest]
#[case::both_fine(Ok(()), Ok(()), None)]
#[case::the_recorder(recorder_failure(), Ok(()), Some("links-failed"))]
#[case::the_log(Ok(()), log_failure(), Some("event-log-failed"))]
#[case::both(recorder_failure(), log_failure(), Some("links-failed"))]
fn a_recorder_that_fails_to_stop_is_reported_before_an_event_log_that_fails_to_close(
    #[case] stopped: Result<(), PlayError>,
    #[case] closed: Result<(), EventLogError>,
    #[case] expected: Option<&str>,
) {
    let reported = stopped_and_closed(stopped, closed).err();
    assert_eq!(reported.as_ref().map(PlayError::kind), expected);
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_traffic_fails_ends_with_it_and_stops_it_before_removing_its_testbed() {
    let log = CallLog::default();
    let start = Instant::now();
    let traffic = FakeRecorder::new(&log).failing_after(Duration::from_secs(6));
    let result = Drive::new(&plan(), &log).recorder(traffic).run().await;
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
    let result = Drive::new(&plan(), &log).run().await;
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
async fn a_run_records_its_t_0_in_its_run_toml_in_utc_as_the_wall_clock_reads_it_with_its_setup() {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = run_dir(tmp.path());
    let log = CallLog::with([Rule::lasting(
        Call::BootContainer(node_id(3)),
        Duration::from_millis(4_321),
    )]);
    Drive::new(&plan(), &log)
        .run_into(dir.clone())
        .await
        .expect("run");
    assert_eq!(dir.recorded().expect("read").start, Some(t0()));
    let text = fs::read_to_string(dir.path().join("run.toml")).expect("run.toml");
    assert!(
        text.contains("\nstart = \"2026-12-30T10:15:30.125Z\"\n"),
        "{text}"
    );
    assert!(
        text.contains("\n[setup]\ntook_ms = 4321\n\n[setup.boot_ms]\n3 = 4321\n"),
        "the setup's time and node 3's boot, the only step that took any: {text}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_t_0_cannot_be_recorded_removes_its_testbed_before_recording() {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = run_dir(tmp.path());
    // Its directory gone, and its `run.toml` with it.
    fs::remove_dir_all(dir.path()).expect("removed");
    let log = CallLog::default();
    let start = Instant::now();
    let result = Drive::new(&plan(), &log).run_into(dir).await;
    let Err(
        error @ RunError::Play {
            source,
            teardown: None,
        },
    ) = &result
    else {
        panic!("{result:?}");
    };
    assert_eq!(error.kind(), "start-record-failed");
    assert!(
        matches!(
            **source,
            PlayError::Start(OutputError::Io { action: "read", .. })
        ),
        "{source:?}"
    );
    assert_eq!(start.elapsed(), Duration::ZERO);
    let calls = log.calls();
    assert!(
        !calls.contains(&Call::StartRecording),
        "never recording: {calls:?}"
    );
    assert_eq!(calls.last(), Some(&Call::StopMedium));
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_event_fails_ends_with_it_and_removes_its_testbed() {
    let plan = with_events("[[events]]\nat_s = 6\nkind = \"radar\"\nnode = 4\n");
    let radar = Call::SimulateRadar(Radio::new(node_id(4), Band::Mesh5));
    let log = CallLog::with([Rule::fail(radar)]);
    let start = Instant::now();
    let result = Drive::new(&plan, &log).run().await;
    let Err(error @ RunError::Play { teardown: None, .. }) = result else {
        panic!("{result:?}");
    };
    assert_eq!(error.kind(), "event-failed");
    assert_eq!(start.elapsed(), Duration::from_secs(6));
    assert_eq!(log.calls().last(), Some(&Call::StopMedium));
}

#[test]
fn a_run_whose_event_row_cannot_be_written_ends_with_it_and_reports_it_once() {
    let plan = with_events("[[events]]\nat_s = 6\nkind = \"radar\"\nnode = 4\n");
    let log = CallLog::default();
    let runtime = paused_runtime();
    let tmp = tempfile::tempdir().expect("a directory");
    let lines = logged(|| {
        // A disk with no room left.
        let events = EventLog::on_device(Path::new("/dev/full"));
        let result = runtime.block_on(drive(
            &mut RunLock::fake(),
            &plan,
            ports(&log),
            FakeRecorder::new(&log),
            files(run_dir(tmp.path()), events),
            MINUTE,
            future::pending(),
        ));
        let Err(error @ RunError::Play { teardown: None, .. }) = result else {
            panic!("{result:?}");
        };
        assert_eq!(error.kind(), "event-log-failed");
    });
    // The run's failure, and not the event log's again when it is closed.
    let errors: Vec<&str> = lines
        .lines()
        .filter(|line| line.contains("ERROR"))
        .collect();
    assert_eq!(errors.len(), 1, "{lines}");
    assert!(
        errors[0].contains("the run cannot go on; removing the testbed"),
        "{lines}"
    );
    assert_eq!(log.calls().last(), Some(&Call::StopMedium));
}

#[tokio::test(start_paused = true)]
async fn a_run_that_ends_during_a_nodes_boot_removes_all_of_its_testbed() {
    let plan = with_events(
        "[[events]]\nat_s = 5\nkind = \"crash\"\nnode = 4\n\
         [[events]]\nat_s = 50\nkind = \"node_up\"\nnode = 4\n",
    );
    // The setup's boot, at once; node 4's boot after its crash, longer than the run.
    let log =
        CallLog::with([
            Rule::lasting(Call::BootContainer(node_id(4)), Duration::from_secs(3600)).nth(2),
        ]);
    let ended = Drive::new(&plan, &log).run().await.expect("run");
    assert_eq!(ended, RunEnding::Elapsed);
    let calls = log.calls();
    let boot = calls
        .iter()
        .rposition(|call| *call == Call::BootContainer(node_id(4)))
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
            Call::RemoveContainer(node_id(1)),
            Call::RemoveContainer(node_id(4)),
            Call::DetachNode(Netns::Node(node_id(1))),
            Call::DetachNode(Netns::Node(node_id(4))),
            Call::DestroyRadios,
            Call::DeleteNamespace(Netns::Node(node_id(4))),
            Call::DeleteNamespace(Netns::Eud(node_id(1))),
            Call::DeleteNamespace(Netns::Node(node_id(1))),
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
    Drive::new(&plan, &log)
        .ports(ports)
        .run()
        .await
        .expect("run");
    // The four directions, both bands, set once, before the boot; the cue at t = 0 finds
    // nothing left to set.
    let updates = medium.updates();
    assert_eq!(updates.len(), 4, "{updates:?}");
    assert!(
        snrs(&updates).iter().all(|u| u.snr == CUT_SNR),
        "{updates:?}"
    );
    let sets: Vec<Call> = log
        .calls()
        .into_iter()
        .filter(|call| matches!(call, Call::SetLinks(_)))
        .collect();
    assert_eq!(sets, [Call::SetLinks(4)]);
}

#[rstest]
#[case::elapsed(None, RunEnding::Elapsed)]
#[case::stopped(
    Some(()),
    RunEnding::Stopped {
        after: Duration::ZERO,
    }
)]
#[tokio::test(start_paused = true)]
async fn a_run_removes_its_testbed_however_the_hold_ends(
    #[case] stop: Option<()>,
    #[case] ending: RunEnding,
) {
    let log = CallLog::default();
    let stop = async move {
        match stop {
            Some(()) => {}
            None => future::pending().await,
        }
    };
    let ended = Drive::new(&plan(), &log)
        .stop(stop)
        .run()
        .await
        .expect("run");
    assert_eq!(ended, ending);
    assert_eq!(log.calls().last(), Some(&Call::StopMedium));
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
    let plan = plan();
    let result = tokio::select! {
        result = Drive::new(&plan, &log).ports(ports).run() => result,
        () = medium_dies => unreachable!("stops the medium, then waits forever"),
    };
    assert!(
        matches!(result, Err(RunError::MediumStopped { teardown: None })),
        "{result:?}"
    );
    assert_eq!(start.elapsed(), Duration::from_secs(10));
    let calls = log.calls();
    let removal = &calls[calls.len().saturating_sub(6)..];
    assert_eq!(
        removal,
        [
            Call::RemoveContainer(node_id(3)),
            Call::DetachNode(Netns::Node(node_id(3))),
            Call::DestroyRadios,
            Call::DeleteNamespace(Netns::Eud(node_id(3))),
            Call::DeleteNamespace(Netns::Node(node_id(3))),
            Call::StopMedium,
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_run_whose_node_cannot_boot_again_fails_and_removes_its_testbed() {
    let node = node_id(4);
    let plan = with_events(
        "[[events]]\nat_s = 5\nkind = \"crash\"\nnode = 4\n\
         [[events]]\nat_s = 20\nkind = \"node_up\"\nnode = 4\n",
    );
    // The setup's boot of node 4 goes; the one after its crash fails.
    let log = CallLog::with([Rule::fail(Call::BootContainer(node)).nth(2)]);
    let start = Instant::now();
    let result = Drive::new(&plan, &log).run().await;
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

#[rstest]
#[case::the_medium(Call::StartMedium(2))]
#[case::the_eud_link(Call::AddEudLink(node_id(3)))]
#[case::the_containers_files(Call::PrepareContainer(node_id(3)))]
#[case::the_boot(Call::BootContainer(node_id(3)))]
#[tokio::test(start_paused = true)]
async fn a_testbed_that_cannot_be_built_is_not_held(#[case] failing: Call) {
    let log = CallLog::with([Rule::fail(failing)]);
    let start = Instant::now();
    let result = Drive::new(&plan(), &log).run().await;
    assert!(matches!(result, Err(RunError::Setup(_))), "{result:?}");
    assert_eq!(start.elapsed(), Duration::ZERO);
}

/// A port that warns as it acts, as an adapter warns of what it could not undo.
#[derive(Debug)]
struct Warning<T>(T);

impl Namespaces for Warning<FakeNamespaces> {
    fn make(&mut self, new: NewNetns) -> impl Future<Output = Result<NetnsFd, NetnsError>> + Send {
        let made = self.0.make(new);
        async move {
            warn!("making a namespace");
            made.await
        }
    }

    fn delete(&mut self, netns: NetnsFd) -> impl Future<Output = Result<(), NetnsError>> + Send {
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
    ) -> impl Future<Output = Result<(), LinkError>> + Send {
        self.0.add_eud_link(link)
    }
}

impl LinkEvents for Warning<FakeLinks> {
    fn set_state(
        &self,
        end: Placed<'_, VethEnd>,
    ) -> impl Future<Output = Result<(), LinkError>> + Send {
        self.0.set_state(end)
    }

    fn detach_node(&self, node: &NetnsFd) -> impl Future<Output = Result<(), LinkError>> + Send {
        let detached = self.0.detach_node(node);
        async move {
            warn!("detaching a node");
            detached.await
        }
    }

    fn clear_node(
        &self,
        node: Placed<'_, &NodeBed>,
    ) -> impl Future<Output = Result<(), LinkError>> + Send {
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
    let runtime = paused_runtime();
    let lines = logged(|| {
        let run = Drive::new(&plan, &log)
            .ports(warning)
            .duration(Duration::from_secs(10))
            .run();
        assert_eq!(runtime.block_on(run).expect("run"), RunEnding::Elapsed);
    });
    for context in [
        "up{nodes=2}:node{node=1}:step{kind=add-namespace netns=skein-1}: ",
        "up{nodes=2}:node{node=1}:step{kind=add-namespace netns=skein-1-eud}: ",
        "up{nodes=2}:node{node=4}:step{kind=add-namespace netns=skein-4}: ",
        "hold:event{kind=crash t_s=5.0 node=4}:step{kind=clear}: ",
        "down:step{kind=detach-node node=1}: ",
        "down:step{kind=remove-namespace netns=skein-1}: ",
    ] {
        assert!(lines.contains(context), "{context} in:\n{lines}");
    }
}
