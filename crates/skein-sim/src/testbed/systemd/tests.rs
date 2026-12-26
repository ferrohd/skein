// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of systemd over D-Bus: unit names, states and job results read back, and each job ending
//! with its own signal and saying why it failed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rstest::rstest;
use skein_common::testing::node_id;

use super::*;

fn job_path(id: u32) -> OwnedObjectPath {
    OwnedObjectPath::try_from(format!("/org/freedesktop/systemd1/job/{id}")).expect("a path")
}

/// Sets its flag when dropped.
struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// `JobRemoved` signals of these jobs and results; `dropped` is set when the stream is dropped.
fn signals(
    ended: &[(u32, &str)],
    dropped: &Arc<AtomicBool>,
) -> impl Stream<Item = zbus::Result<(OwnedObjectPath, String)>> + use<> {
    let items: Vec<_> = ended
        .iter()
        .map(|&(id, result)| Ok((job_path(id), result.to_owned())))
        .collect();
    let flag = Dropped(Arc::clone(dropped));
    futures::stream::iter(items).map(move |item| {
        // Moves the flag into the closure, so it drops with the stream.
        let _ = &flag;
        item
    })
}

#[rstest]
#[case::its_own_among_others(vec![(41, "failed"), (42, "done"), (43, "failed")], Ok(()))]
#[case::only_anothers(vec![(41, "done")], Err("no-job-result"))]
#[case::none(vec![], Err("no-job-result"))]
#[tokio::test]
async fn a_job_ends_with_its_own_signal_whatever_the_others_say(
    #[case] ended: Vec<(u32, &str)>,
    #[case] expected: Result<(), &str>,
) {
    let dropped = Arc::new(AtomicBool::new(false));
    let outcome = job_ended(
        Job::Start,
        Unit::Wmediumd,
        &job_path(42),
        signals(&ended, &dropped),
        async || unreachable!("a job that is done needs no explanation"),
    )
    .await;
    assert_eq!(outcome.map_err(|e| e.kind()), expected);
    assert!(dropped.load(Ordering::SeqCst), "signals dropped");
}

/// `JobRemoved` signals as systemd sent them: (job ID, unit, result). Recorded on 2026-12-21 in a
/// NixOS VM of the flake's nixpkgs (systemd 262.2) with `busctl monitor --json=short`, while
/// `systemctl` started at once `rec-ok@1..3` (`Type=notify`, ready after a moment), `rec-fail`
/// (exits 1) and `rec-timeout` (never ready, `TimeoutStartSec=3`), as a run boots its
/// containers; then stopped `rec-ok@1..3` and `rec-ok@9`, which never ran, at once; then
/// stopped `rec-slow`, whose start was still pending. Jobs end out of order, among a job of
/// another unit (the instances' slice).
const RECORDED: &[(u32, &str, &str)] = &[
    (525, "system-rec\\x2dok.slice", "done"),
    (593, "rec-fail.service", "failed"),
    (524, "rec-ok@1.service", "done"),
    (591, "rec-ok@2.service", "done"),
    (592, "rec-ok@3.service", "done"),
    (594, "rec-timeout.service", "failed"),
    (599, "rec-ok@9.service", "done"),
    (596, "rec-ok@1.service", "done"),
    (597, "rec-ok@2.service", "done"),
    (598, "rec-ok@3.service", "done"),
    (600, "rec-slow.service", "canceled"),
    (666, "rec-slow.service", "done"),
];

/// The jobs and results of [`RECORDED`].
fn recorded() -> Vec<(u32, &'static str)> {
    RECORDED
        .iter()
        .map(|&(id, _unit, result)| (id, result))
        .collect()
}

#[rstest]
// What each job did, as `systemctl` reported it during the recording: a start that timed out
// fails its job, and the start a stop replaced is cancelled.
#[case::the_start_of_rec_ok_1(524, None)]
#[case::the_start_of_rec_ok_2(591, None)]
#[case::the_start_of_rec_ok_3(592, None)]
#[case::the_start_of_rec_fail(593, Some(JobResult::Failed))]
#[case::the_start_of_rec_timeout(594, Some(JobResult::Failed))]
#[case::the_stop_of_rec_ok_1(596, None)]
#[case::the_stop_of_rec_ok_9_which_never_ran(599, None)]
#[case::the_start_of_rec_slow(600, Some(JobResult::Canceled))]
#[case::the_stop_of_rec_slow(666, None)]
#[tokio::test]
async fn each_job_of_a_recorded_transcript_ends_with_its_own_signal(
    #[case] job: u32,
    #[case] expected: Option<JobResult>,
) {
    let outcome = job_ended(
        Job::Start,
        Unit::Wmediumd,
        &job_path(job),
        signals(&recorded(), &Arc::new(AtomicBool::new(false))),
        async || None,
    )
    .await;
    let ended = match outcome {
        Ok(()) => None,
        Err(SystemdError::Job { result, .. }) => Some(result),
        Err(other) => panic!("{other:?}"),
    };
    assert_eq!(ended, expected);
}

#[tokio::test]
async fn a_job_whose_signal_is_not_in_a_recorded_transcript_has_no_result() {
    // As when the bus closes first.
    let missing = job_ended(
        Job::Stop,
        Unit::Wmediumd,
        &job_path(595),
        signals(&recorded(), &Arc::new(AtomicBool::new(false))),
        async || None,
    )
    .await;
    assert_eq!(missing.map_err(|e| e.kind()), Err("no-job-result"));
}

#[tokio::test]
async fn a_failed_job_is_explained_only_once_its_signals_are_dropped() {
    let dropped = Arc::new(AtomicBool::new(false));
    let outcome = job_ended(
        Job::Stop,
        Unit::Container(node_id(3)),
        &job_path(7),
        signals(&[(7, "timeout"), (8, "done")], &dropped),
        async || {
            // While the signals live, zbus could not read this reply (`job_ended`).
            assert!(
                dropped.load(Ordering::SeqCst),
                "signals held while explaining"
            );
            Some("timeout".to_owned())
        },
    )
    .await;
    let Err(SystemdError::Job {
        job,
        unit,
        result,
        unit_result,
    }) = outcome
    else {
        panic!("a timeout is not done: {outcome:?}");
    };
    assert_eq!(
        (job, unit, result, unit_result.as_deref()),
        (
            Job::Stop,
            Unit::Container(node_id(3)),
            JobResult::Timeout,
            Some("timeout")
        )
    );
}

#[tokio::test]
async fn a_job_result_skein_sim_does_not_know_is_a_failure_that_says_what_systemd_said() {
    let outcome = job_ended(
        Job::Start,
        Unit::Wmediumd,
        &job_path(9),
        signals(&[(9, "hibernated")], &Arc::new(AtomicBool::new(false))),
        async || Some("exit-code".to_owned()),
    )
    .await;
    let Err(error @ SystemdError::UnknownJobResult { .. }) = outcome else {
        panic!("an unknown result is not done: {outcome:?}");
    };
    assert_eq!(
        error.to_string(),
        "starting wmediumd.service: a job result skein-sim does not know \
         (the service's result: exit-code)"
    );
    let source = std::error::Error::source(&error).map(ToString::to_string);
    assert_eq!(source.as_deref(), Some("unknown job result \"hibernated\""));
}

#[rstest]
#[case::wmediumd(Unit::Wmediumd, "wmediumd.service")]
#[case::a_container(Unit::Container(node_id(7)), "container@skein-7.service")]
#[case::the_last_container(Unit::Container(node_id(254)), "container@skein-254.service")]
fn units_are_named_as_systemd_names_them(#[case] unit: Unit, #[case] name: &str) {
    assert_eq!(unit.to_string(), name);
}

#[test]
fn every_job_result_reads_back_from_systemds_name() {
    skein_common::name::assert_text_forms::<JobResult>(&[
        "done",
        "canceled",
        "timeout",
        "failed",
        "dependency",
        "skipped",
        "invalid",
        "assert",
        "unsupported",
        "collected",
        "once",
        "frozen",
        "concurrency",
    ]);
}

#[test]
fn every_state_reads_back_from_systemds_name_and_only_stopped_ones_are_not_running() {
    skein_common::name::assert_text_forms::<ActiveState>(&[
        "active",
        "reloading",
        "inactive",
        "failed",
        "activating",
        "deactivating",
        "maintenance",
        "refreshing",
    ]);
    let stopped: Vec<ActiveState> = ActiveState::VARIANTS
        .iter()
        .copied()
        .filter(|s| !s.is_running())
        .collect();
    assert_eq!(stopped, [ActiveState::Inactive, ActiveState::Failed]);
    assert_eq!(
        "dead".parse::<ActiveState>().map_err(|e| e.to_string()),
        Err("unknown active state \"dead\"".to_owned())
    );
}

#[test]
fn a_failed_job_says_what_failed_and_why_the_service_stopped() {
    let error = SystemdError::Job {
        job: Job::Start,
        unit: Unit::Wmediumd,
        result: JobResult::Failed,
        unit_result: Some("exit-code".to_owned()),
    };
    assert_eq!(
        error.to_string(),
        "starting wmediumd.service: job failed (the service's result: exit-code)"
    );
}

#[test]
fn a_job_without_a_result_says_what_it_was_doing_to_which_unit() {
    // Every job and one unit of each variant, each text from a match without a `_` arm: a new
    // variant does not compile here until its text is pinned.
    for &job in Job::VARIANTS {
        let doing = match job {
            Job::Start => "starting",
            Job::Stop => "stopping",
        };
        for unit in [Unit::Wmediumd, Unit::Container(node_id(7))] {
            let name = match unit {
                Unit::Wmediumd => "wmediumd.service",
                Unit::Container(_) => "container@skein-7.service",
            };
            let error = SystemdError::NoJobResult { job, unit };
            assert_eq!(
                error.to_string(),
                format!("{doing} {name}: no result from systemd"),
                "{job:?} {unit:?}"
            );
        }
    }
}
