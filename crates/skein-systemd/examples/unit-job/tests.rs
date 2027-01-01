// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of unit-job's command line: clap's own checks of it, and the spans `--within` reads.

use clap::CommandFactory;
use clap::error::ErrorKind;
use rstest::rstest;
use skein_common::testing::{ms, secs};
use skein_systemd::testing::{limit, unit_name};
use skein_systemd::{Command, ServiceResult};

use super::*;

#[test]
fn the_command_line_passes_claps_own_checks() {
    Cli::command().debug_assert();
}

#[rstest]
#[case::milliseconds("200ms", ms(200))]
#[case::seconds("2s", secs(2.0))]
fn within_reads_a_friendly_span_longer_than_zero(#[case] text: &str, #[case] read: Duration) {
    assert_eq!(within(text).ok(), Some(limit(read)));
}

#[rstest]
#[case::zero("0ms", |e: &WithinError| matches!(e, WithinError::Zero(_)))]
#[case::negative("-1s", |e: &WithinError| matches!(e, WithinError::Negative))]
#[case::a_bare_number("200", |e: &WithinError| matches!(e, WithinError::Syntax(_)))]
#[case::iso_8601("PT1S", |e: &WithinError| matches!(e, WithinError::Syntax(_)))]
fn within_refuses_a_span_that_is_no_bound(
    #[case] text: &str,
    #[case] refusal: fn(&WithinError) -> bool,
) {
    match within(text) {
        Err(e) => assert!(refusal(&e), "{text}: {e:?}"),
        Ok(bound) => panic!("{text}: read as {bound:?}"),
    }
}

#[test]
fn a_stop_within_a_span_reads_its_job_unit_and_bound() {
    let cli = Cli::try_parse_from([
        "unit-job",
        "stop",
        "wpa_supplicant@mesh5.service",
        "--within",
        "4.9s",
    ])
    .expect("a stop within 4.9 s");
    assert_eq!(cli.job, JobArg::Stop);
    assert_eq!(cli.unit.as_str(), "wpa_supplicant@mesh5.service");
    assert_eq!(cli.within, Some(limit(ms(4_900))));
}

#[rstest]
#[case::a_templates_own_name(
    ["unit-job", "start", "wpa_supplicant@.service"],
    ErrorKind::ValueValidation
)]
#[case::a_job_it_does_not_time(
    ["unit-job", "restart", "wpa_supplicant@mesh24.service"],
    ErrorKind::InvalidValue
)]
fn a_bad_argument_is_refused_before_any_job(#[case] args: [&str; 3], #[case] kind: ErrorKind) {
    let refused = Cli::try_parse_from(args).expect_err("refused");
    assert_eq!(refused.kind(), kind, "{refused}");
}

/// The unit the exit statuses' cases name.
fn mesh5() -> UnitName {
    unit_name("wpa_supplicant@mesh5.service")
}

/// A stop systemd ended with `result`.
fn stop_ended(result: JobResult) -> JobError {
    JobError::Systemd(SystemdError::Job {
        job: Job::Stop,
        unit: mesh5(),
        result,
        unit_result: None,
    })
}

/// A stop that left the service killed at its `TimeoutStopSec`.
fn killed() -> JobError {
    let Stopped::Unclean(failure) = Stopped::from(ServiceResult::Timeout) else {
        panic!("a timeout leaves the service failed");
    };
    JobError::Unclean {
        unit: mesh5(),
        failure,
    }
}

#[rstest]
#[case::no_result_from_systemd(
    JobError::Systemd(SystemdError::NoJobResult { job: Job::Stop, unit: mesh5() }),
    1
)]
#[case::a_job_systemd_failed(stop_ended(JobResult::Failed), 1)]
#[case::a_stop_that_left_the_service_killed(killed(), 3)]
#[case::a_command_past_its_deadline(
    JobError::Systemd(SystemdError::Timeout { command: Command::Stop, unit: mesh5(), bound: ms(200) }),
    4
)]
#[case::a_job_past_its_own_job_timeout(stop_ended(JobResult::Timeout), 4)]
fn each_way_a_job_fails_has_its_documented_exit_status(
    #[case] error: JobError,
    #[case] status: u8,
) {
    assert_eq!(error.exit_status(), status);
}
