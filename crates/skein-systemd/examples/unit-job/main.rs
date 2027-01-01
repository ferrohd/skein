// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Times one systemd job as radiod will run it (ADR-186, ADR-192 item 2): over D-Bus through
//! skein-systemd, within a [`Bound::Within`], from the job's request to its own `JobRemoved`, a
//! stop with its read of how the service's run ended. The `wpa-supplicant` VM test measures the
//! `wpa_supplicant@` units' start and stop jobs with it within radiod's [`COMMAND_BOUND`], which
//! they set (ADR-208), so a job that outlasts the bound fails.
//!
//! Its exit status:
//! - 0: the job ended within its bound, and it prints the duration in whole microseconds;
//! - 1 (`FAILED`): systemd failed the job, or the bus did;
//! - 2: clap refused an argument, after its usage;
//! - 3 (`UNCLEAN`): a stop left a service that did not stop cleanly, killed at its
//!   `TimeoutStopSec` or failed before;
//! - 4 (`TIMED_OUT`): the job outlasted its bound. With the `wpa_supplicant@` units' timeouts, a
//!   stop systemd has to kill ends so, and the next stop exits with `UNCLEAN`.
//!
//! `--within` bounds the job by another span, to measure where jobs take longer, as on the T27
//! bench's reference cards, whose units' `TimeoutStopSec` and `JobTimeoutSec`, at most the bound,
//! must then be raised too. `--hold` keeps the connection to systemd open after the job until
//! stdin closes, so a test reads the references the client still holds while it is connected.

use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, ValueEnum};
use jiff::fmt::friendly::SpanParser;
use skein_common::error::ErrorChain;
use skein_systemd::{
    Bound, COMMAND_BOUND, Job, Limit, ServiceFailure, Stopped, Systemd, SystemdError, UnitName,
    UnitNameError, ZeroLimit,
};
use thiserror::Error;
use tokio::time::Instant;

/// Times a start or a stop of a systemd unit as radiod runs it, over D-Bus within a bound.
#[derive(Debug, Parser)]
#[command(name = "unit-job")]
struct Cli {
    /// The job.
    job: JobArg,
    /// The unit, as systemd names it: `wpa_supplicant@mesh24.service`.
    #[arg(value_parser = unit_name)]
    unit: UnitName,
    /// The job's bound, a span in jiff's friendly format (`200ms`, `4.9s`); radiod's command bound
    /// if none.
    #[arg(long, value_name = "SPAN", value_parser = within)]
    within: Option<Limit>,
    /// Keep the connection to systemd open after the job until stdin closes.
    #[arg(long)]
    hold: bool,
}

/// A job `unit-job` times.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum JobArg {
    /// Start the unit.
    Start,
    /// Stop the unit, and read how the service's run ended.
    Stop,
}

impl From<JobArg> for Job {
    fn from(job: JobArg) -> Self {
        match job {
            JobArg::Start => Self::Start,
            JobArg::Stop => Self::Stop,
        }
    }
}

/// The unit named `text`, or why it is none with the reason its error keeps as its source, which
/// clap would not print.
fn unit_name(text: &str) -> Result<UnitName, String> {
    text.parse()
        .map_err(|e: UnitNameError| ErrorChain(&e).to_string())
}

/// The exit status of a job systemd failed, or the bus.
const FAILED: u8 = 1;
/// The exit status of a stop that left a service that did not stop cleanly.
const UNCLEAN: u8 = 3;
/// The exit status of a job that outlasted its bound.
const TIMED_OUT: u8 = 4;

/// Why a `--within` span is no bound.
#[derive(Debug, Error)]
enum WithinError {
    /// Not a span in jiff's friendly format: an ISO 8601 duration (`PT1S`) or a bare number is
    /// none.
    #[error("not a span such as `200ms` or `4.9s`")]
    Syntax(#[source] jiff::Error),
    /// A negative span, as `-1s`.
    #[error("a negative span")]
    Negative,
    /// No time at all.
    #[error(transparent)]
    Zero(#[from] ZeroLimit),
}

/// The bound a `--within` span gives.
fn within(text: &str) -> Result<Limit, WithinError> {
    let span = SpanParser::new()
        .parse_duration(text)
        .map_err(WithinError::Syntax)?;
    if span.is_negative() {
        return Err(WithinError::Negative);
    }
    Ok(Limit::try_from(span.unsigned_abs())?)
}

/// Why a timed job failed.
#[derive(Debug, Error)]
enum JobError {
    /// systemd did not do what it was asked, or not in time.
    #[error(transparent)]
    Systemd(#[from] SystemdError),
    /// The stop left a service that did not stop cleanly.
    #[error("{unit} did not stop cleanly: its run ended with `{failure}`")]
    Unclean {
        /// The unit.
        unit: UnitName,
        /// How its run ended.
        failure: ServiceFailure,
    },
}

impl JobError {
    /// The exit status it ends unit-job with.
    const fn exit_status(&self) -> u8 {
        match self {
            Self::Systemd(SystemdError::Timeout { .. }) => TIMED_OUT,
            Self::Systemd(
                SystemdError::Bus(_)
                | SystemdError::Job { .. }
                | SystemdError::UnknownJobResult { .. }
                | SystemdError::NoJobResult { .. }
                | SystemdError::UnknownServiceResult { .. }
                | SystemdError::UnknownState { .. },
            ) => FAILED,
            Self::Unclean { .. } => UNCLEAN,
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let limit = cli.within.unwrap_or(COMMAND_BOUND);
    let systemd = match Systemd::connect(Bound::Within(limit)).await {
        Ok(systemd) => systemd,
        Err(e) => return failed(&JobError::from(e)),
    };
    let status = match timed(&systemd, cli.job.into(), &cli.unit).await {
        Ok(took) => {
            println!("{}", took.as_micros());
            ExitCode::SUCCESS
        }
        Err(e) => failed(&e),
    };
    if cli.hold {
        hold_until_stdin_closes();
    }
    status
}

/// Says why unit-job failed, and the exit status that says so.
fn failed(e: &JobError) -> ExitCode {
    eprintln!("unit-job: {}", ErrorChain(e));
    ExitCode::from(e.exit_status())
}

/// Blocks until stdin closes, with the connection to systemd open meanwhile, and with it every
/// reference the client holds: the bus drops a client's references only when it leaves. The
/// connection's reader does not run meanwhile, which a connection that asks for nothing does not
/// need.
fn hold_until_stdin_closes() {
    if let Err(e) = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink()) {
        eprintln!("unit-job: reading stdin: {e}");
    }
}

/// How long `job` of `unit` took, timed around skein-systemd's command alone, not the connection.
async fn timed(systemd: &Systemd, job: Job, unit: &UnitName) -> Result<Duration, JobError> {
    let began = Instant::now();
    match job {
        Job::Start => systemd.start(unit).await?,
        Job::Stop => match systemd.stop(unit).await? {
            Stopped::Clean | Stopped::NoServiceResult => {}
            Stopped::Unclean(failure) => {
                return Err(JobError::Unclean {
                    unit: unit.clone(),
                    failure,
                });
            }
        },
    }
    Ok(began.elapsed())
}

#[cfg(test)]
mod tests;
