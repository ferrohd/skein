// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of systemd over D-Bus: unit names, states and job results read back, and each job ending
//! with its own signal and saying why it failed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rstest::rstest;

use super::testing::unit_name;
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
        &unit_name("wmediumd.service"),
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
        &unit_name("wmediumd.service"),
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
        &unit_name("wmediumd.service"),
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
        &unit_name("container@skein-3.service"),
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
            unit_name("container@skein-3.service"),
            JobResult::Timeout,
            Some("timeout")
        )
    );
}

#[tokio::test]
async fn a_job_result_skein_systemd_does_not_know_is_a_failure_that_says_what_systemd_said() {
    let outcome = job_ended(
        Job::Start,
        &unit_name("wmediumd.service"),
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
        "starting wmediumd.service: a job result skein-systemd does not know \
         (the service's result: exit-code)"
    );
    let source = std::error::Error::source(&error).map(ToString::to_string);
    assert_eq!(source.as_deref(), Some("unknown job result \"hibernated\""));
}

#[rstest]
// systemd.unit(5)'s examples, and units this crate's consumers name.
#[case::a_plain_service("wmediumd.service")]
#[case::an_instance("container@skein-254.service")]
#[case::an_instance_of_the_man_page("getty@tty3.service")]
#[case::dots_in_the_prefix("dbus-org.freedesktop.network1.service")]
#[case::an_escaped_path("dev-sda.device")]
#[case::the_root_mount("-.mount")]
#[case::a_target("default.target")]
#[case::a_scope("init.scope")]
#[case::an_escape_of_a_recorded_transcript("system-rec\\x2dok.slice")]
#[case::colons_and_underscores("a:b_c.timer")]
fn names_systemd_loads_are_unit_names(#[case] name: &str) {
    let parsed: UnitName = name.parse().expect("a unit name");
    assert_eq!(
        (parsed.as_str(), parsed.to_string()),
        (name, name.to_owned())
    );
    assert_eq!(UnitName::try_from(name.to_owned()), Ok(parsed));
}

#[rstest]
#[case::empty("", UnitNameProblem::NoType)]
#[case::without_a_type("wmediumd", UnitNameProblem::NoType)]
#[case::with_an_unknown_type(
    "wmediumd.conf",
    UnitNameProblem::UnknownType(UnknownName::of::<UnitType>("conf"))
)]
#[case::with_a_type_of_the_wrong_case(
    "wmediumd.Service",
    UnitNameProblem::UnknownType(UnknownName::of::<UnitType>("Service"))
)]
#[case::a_type_alone(".service", UnitNameProblem::Empty)]
#[case::a_template("container@.service", UnitNameProblem::Template)]
#[case::an_instance_of_no_template("@skein-7.service", UnitNameProblem::Empty)]
#[case::a_second_at("container@skein@7.service", UnitNameProblem::Character('@'))]
#[case::a_space("wpa supplicant.service", UnitNameProblem::Character(' '))]
#[case::a_slash("dev/sda.device", UnitNameProblem::Character('/'))]
#[case::a_letter_beyond_ascii("nœud.service", UnitNameProblem::Character('œ'))]
fn text_systemd_refuses_is_no_unit_name(#[case] name: &str, #[case] problem: UnitNameProblem) {
    let error = name.parse::<UnitName>().expect_err("not a unit name");
    assert_eq!(error.problem(), &problem);
    assert_eq!(UnitName::try_from(name.to_owned()), Err(error));
}

#[test]
fn a_unit_name_has_at_most_255_characters() {
    let longest = format!("{}.service", "a".repeat(247));
    assert_eq!(unit_name(&longest).as_str().len(), 255);
    let longer = format!("a{longest}");
    let problem = longer.parse::<UnitName>().map_err(|e| e.problem().clone());
    assert_eq!(problem, Err(UnitNameProblem::TooLong(256)));
}

#[test]
fn a_name_that_is_no_unit_name_says_which_and_why() {
    let error = "wmediumd.conf"
        .parse::<UnitName>()
        .expect_err("not a unit name");
    let mut chain = vec![error.to_string()];
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        chain.push(cause.to_string());
        source = cause.source();
    }
    assert_eq!(
        chain,
        [
            "\"wmediumd.conf\" is not a unit name",
            "the type suffix",
            "unknown unit type \"conf\"",
        ]
    );
}

#[test]
fn every_unit_type_reads_back_from_systemds_name_and_names_units() {
    skein_common::name::assert_text_forms::<UnitType>(&[
        "service",
        "socket",
        "device",
        "mount",
        "automount",
        "swap",
        "target",
        "path",
        "timer",
        "slice",
        "scope",
    ]);
    for unit_type in UnitType::VARIANTS {
        let name = format!("skein.{unit_type}");
        assert_eq!(unit_name(&name).as_str(), name);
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
        unit: unit_name("wmediumd.service"),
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
    // Every job, each text from a match without a `_` arm: a new variant does not compile here
    // until its text is pinned.
    for &job in Job::VARIANTS {
        let doing = match job {
            Job::Start => "starting",
            Job::Stop => "stopping",
        };
        for name in ["wmediumd.service", "container@skein-7.service"] {
            let error = SystemdError::NoJobResult {
                job,
                unit: unit_name(name),
            };
            assert_eq!(
                error.to_string(),
                format!("{doing} {name}: no result from systemd"),
                "{job:?} {name}"
            );
        }
    }
}
