// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skein-radiod`: the shell around skein-radio-core (07 §6.3, ADR-175), a level-triggered
//! reconciler. It loads the node's configuration (05 §5.2 step 1), reads each band's
//! `wpa_supplicant@` unit, plans with its core, and logs and publishes each plan with its reasons.
//! No port runs an action before S3.02 (nl80211) and S3.04 (the units' jobs): each run fails at its
//! band's first action, `no-port`. Its API on `/run/skein/radiod.sock` joins with S3.01m's second
//! part.

mod action;
mod shell;
#[cfg(test)]
mod testing;
mod units;

use std::panic;
use std::process::ExitCode;

use skein_api::radiod::BodyError;
use skein_api::radiod::State;
use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use skein_config::{Loaded, Paths};
use skein_runtime::{Daemon, Notifier, NotifyError, TaskEnd};
use skein_systemd::{Bound, COMMAND_BOUND, Systemd, SystemdError};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::sync::watch;
use tokio::task::{self, JoinError};

use crate::shell::{StartError, Started};
use crate::units::UnitStates;

fn main() -> ExitCode {
    skein_runtime::run(radiod)
}

/// radiod within skein-runtime's `run`: its configuration and its connection to systemd, then its
/// [`life`].
async fn radiod(daemon: &mut Daemon) -> Result<(), Failure> {
    let loaded = load(Paths::standard()).await?;
    // Before `READY=1` and outside the loop, as skein-systemd asks; each command within radiod's
    // bound (ADR-208). A failure here restarts radiod (07 §8.1).
    let systemd = Systemd::connect(Bound::Within(COMMAND_BOUND))
        .await
        .map_err(Failure::Systemd)?;
    // Nothing serves the snapshot until the API, S3.01m's second part.
    life(&loaded, systemd, daemon, drop).await
}

/// Reads and assesses the node's files at `paths` off the loop, as file I/O (`spawn_blocking`). A
/// panic there is radiod's, resumed here, so it ends radiod as one in the loop would.
async fn load(paths: Paths) -> Result<Loaded, Failure> {
    match task::spawn_blocking(move || skein_config::load(&paths)).await {
        Ok(loaded) => Ok(loaded),
        Err(error) => match error.try_into_panic() {
            Ok(payload) => panic::resume_unwind(payload),
            Err(cancelled) => Err(Failure::Load(cancelled)),
        },
    }
}

/// radiod's life on its configuration `loaded` and its units' port `units`: its first plan, whose
/// snapshot's receiver `serve` takes, `READY=1`, and its loop until the daemon's stop.
async fn life<U: UnitStates, N: Notifier>(
    loaded: &Loaded,
    units: U,
    daemon: &mut Daemon<N>,
    serve: impl FnOnce(watch::Receiver<State>),
) -> Result<(), Failure> {
    let (started, snapshot) = Started::start(loaded, units, daemon).await?;
    serve(snapshot);
    started.ready(daemon)?.run(daemon).await?;
    Ok(())
}

/// Why radiod ended before its stop, by its leaf cause, each its own label: systemd then restarts
/// it (`Restart=always`, 07 §8.1).
#[derive(Debug, Error)]
enum Failure {
    /// The configuration's load was cancelled, as the runtime shut down.
    #[error("loading the configuration was cancelled")]
    Load(#[source] JoinError),
    /// systemd's bus could not be reached.
    #[error("connecting to systemd")]
    Systemd(#[source] SystemdError),
    /// The core asked for no observe at its start, against its contract (ADR-183 item 1; #845).
    #[error("the core asked for no observe at its start")]
    NoStartObserve,
    /// The first plan is none `/state` can carry: skein-api and the core disagree.
    #[error("a first plan /state cannot carry")]
    FirstPlan(#[source] BodyError),
    /// `READY=1` could not be sent.
    #[error("READY=1")]
    Ready(#[from] NotifyError),
    /// A supervised task ended before the stop (ADR-206 item 1).
    #[error(transparent)]
    Task(#[from] TaskEnd),
}

impl From<StartError> for Failure {
    fn from(error: StartError) -> Self {
        match error {
            StartError::NoStartObserve => Self::NoStartObserve,
            StartError::FirstPlan(error) => Self::FirstPlan(error),
            StartError::Task(end) => Self::Task(end),
        }
    }
}

/// The kind of a [`Failure`]. The text form is its label (ADR-216).
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FailureKind {
    /// [`Failure::Load`].
    #[strum(to_string = "config-load-cancelled")]
    Load,
    /// [`Failure::Systemd`].
    #[strum(to_string = "systemd-unreachable")]
    Systemd,
    /// [`Failure::NoStartObserve`].
    #[strum(to_string = "no-start-observe")]
    NoStartObserve,
    /// [`Failure::FirstPlan`].
    #[strum(to_string = "first-plan-invalid")]
    FirstPlan,
    /// [`Failure::Ready`].
    #[strum(to_string = "not-ready")]
    Ready,
    /// [`Failure::Task`].
    #[strum(to_string = "task-ended")]
    Task,
}

impl TextForm for FailureKind {
    const WHAT: &'static str = "failure";
}

impl HasKind for Failure {
    type Kind = FailureKind;

    fn kind(&self) -> FailureKind {
        match self {
            Self::Load(_) => FailureKind::Load,
            Self::Systemd(_) => FailureKind::Systemd,
            Self::NoStartObserve => FailureKind::NoStartObserve,
            Self::FirstPlan(_) => FailureKind::FirstPlan,
            Self::Ready(_) => FailureKind::Ready,
            Self::Task(_) => FailureKind::Task,
        }
    }
}

#[cfg(test)]
mod tests;
