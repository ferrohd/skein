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

#[test]
fn a_failed_job_an_unclean_stop_and_a_job_out_of_time_have_exit_statuses_of_their_own() {
    let unit = unit_name("wpa_supplicant@mesh5.service");
    let failed = JobError::Systemd(SystemdError::NoJobResult {
        job: Job::Stop,
        unit: unit.clone(),
    });
    let timed_out = JobError::Systemd(SystemdError::Timeout {
        command: Command::Stop,
        unit: unit.clone(),
        bound: ms(200),
    });
    let Stopped::Unclean(failure) = Stopped::from(ServiceResult::Timeout) else {
        panic!("a timeout leaves the service failed");
    };
    let unclean = JobError::Unclean { unit, failure };
    assert_eq!(
        (
            failed.exit_status(),
            unclean.exit_status(),
            timed_out.exit_status()
        ),
        (1, 3, 4)
    );
}
