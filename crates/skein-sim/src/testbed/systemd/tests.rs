// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of systemd over D-Bus: unit names, states and job results read back, and each job ending
//! with its own signal and saying why it failed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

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

#[tokio::test]
async fn a_job_ends_with_its_own_signal_whatever_the_others_say() {
    for (ended, expected) in [
        (vec![(41, "failed"), (42, "done"), (43, "failed")], Ok(())),
        (vec![(41, "done")], Err("no-job-result")),
        (vec![], Err("no-job-result")),
    ] {
        let dropped = Arc::new(AtomicBool::new(false));
        let outcome = job_ended(
            Job::Start,
            Unit::Wmediumd,
            &job_path(42),
            signals(&ended, &dropped),
            async || unreachable!("a job that is done needs no explanation"),
        )
        .await;
        assert_eq!(outcome.map_err(|e| e.kind()), expected, "{ended:?}");
        assert!(dropped.load(Ordering::SeqCst), "{ended:?}: signals dropped");
    }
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

#[tokio::test]
async fn each_job_of_a_recorded_transcript_ends_with_its_own_signal() {
    let recorded: Vec<(u32, &str)> = RECORDED
        .iter()
        .map(|&(id, _unit, result)| (id, result))
        .collect();
    // What each job did, as `systemctl` reported it during the recording: a start that
    // timed out fails its job, and the start a stop replaced is cancelled.
    for (job, expected) in [
        (524, None),
        (591, None),
        (592, None),
        (593, Some(JobResult::Failed)),
        (594, Some(JobResult::Failed)),
        (596, None),
        (599, None),
        (600, Some(JobResult::Canceled)),
        (666, None),
    ] {
        let outcome = job_ended(
            Job::Start,
            Unit::Wmediumd,
            &job_path(job),
            signals(&recorded, &Arc::new(AtomicBool::new(false))),
            async || None,
        )
        .await;
        let ended = match outcome {
            Ok(()) => None,
            Err(SystemdError::Job { result, .. }) => Some(result),
            Err(other) => panic!("job {job}: {other:?}"),
        };
        assert_eq!(ended, expected, "job {job}");
    }
    // A job whose signal is not among them, as when the bus closes first.
    let missing = job_ended(
        Job::Stop,
        Unit::Wmediumd,
        &job_path(595),
        signals(&recorded, &Arc::new(AtomicBool::new(false))),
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

#[test]
fn units_are_named_as_systemd_names_them() {
    for (unit, name) in [
        (Unit::Wmediumd, "wmediumd.service"),
        (Unit::Container(node_id(7)), "container@skein-7.service"),
        (Unit::Container(node_id(254)), "container@skein-254.service"),
    ] {
        assert_eq!(unit.to_string(), name, "{unit:?}");
    }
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
