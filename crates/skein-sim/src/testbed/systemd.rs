// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! systemd over D-Bus (ADR-097): skein-sim's own proxy of the parts of `org.freedesktop.systemd1` it
//! uses, and jobs waited for as `systemctl` waits for them. It listens for the manager's
//! `JobRemoved` signals before it asks for the job, then waits for the signal of its job, whose
//! result is `done` only if the unit got where it was sent (for a start, past `ExecStartPost` and,
//! for `Type=notify`, its readiness).

use std::fmt;

use futures::StreamExt as _;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedObjectPath};

/// The job mode of every job skein-sim asks for: `systemctl`'s default.
const JOB_MODE: &str = "replace";
/// The result of a job that did what it was asked.
const DONE: &str = "done";

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    /// Asks for the manager's signals, `JobRemoved` among them.
    fn subscribe(&self) -> zbus::Result<()>;

    /// The unit's object, loaded if it is not.
    fn load_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;

    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;

    fn stop_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;

    /// A job ended, with `result`.
    #[zbus(signal)]
    fn job_removed(
        &self,
        id: u32,
        job: OwnedObjectPath,
        unit: String,
        result: String,
    ) -> zbus::Result<()>;
}

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Unit",
    default_service = "org.freedesktop.systemd1",
    assume_defaults = false
)]
trait Unit {
    #[zbus(property)]
    fn active_state(&self) -> zbus::Result<String>;
}

#[zbus::proxy(
    interface = "org.freedesktop.systemd1.Service",
    default_service = "org.freedesktop.systemd1",
    assume_defaults = false
)]
trait Service {
    /// Why the service last stopped: `success`, `exit-code`, `signal`, `timeout`, ….
    #[zbus(property)]
    fn result(&self) -> zbus::Result<String>;
}

/// A connection to systemd on the system bus.
#[derive(Debug, Clone)]
pub struct Systemd {
    connection: Connection,
    manager: ManagerProxy<'static>,
}

impl Systemd {
    /// Connects to systemd and subscribes to its signals.
    ///
    /// # Errors
    /// [`SystemdError::Bus`] if the bus cannot be reached.
    pub async fn connect() -> Result<Self, SystemdError> {
        let connection = Connection::system().await?;
        let manager = ManagerProxy::new(&connection).await?;
        manager.subscribe().await?;
        Ok(Self {
            connection,
            manager,
        })
    }

    /// Starts `unit` and waits until it has started.
    ///
    /// # Errors
    /// [`SystemdError::Job`] if the start did not succeed, or a bus error.
    pub async fn start(&self, unit: &str) -> Result<(), SystemdError> {
        self.job(unit, Job::Start).await
    }

    /// Stops `unit` and waits until it has stopped.
    ///
    /// # Errors
    /// [`SystemdError::Job`] if the stop did not succeed, or a bus error.
    pub async fn stop(&self, unit: &str) -> Result<(), SystemdError> {
        self.job(unit, Job::Stop).await
    }

    /// The state `unit` is in.
    ///
    /// # Errors
    /// A bus error, or [`SystemdError::UnknownState`] for a state this systemd added.
    pub async fn state(&self, unit: &str) -> Result<ActiveState, SystemdError> {
        let path = self.manager.load_unit(unit).await?;
        let state = UnitProxy::builder(&self.connection)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await?
            .active_state()
            .await?;
        state.parse().map_err(|source| SystemdError::UnknownState {
            unit: unit.to_owned(),
            source,
        })
    }

    async fn job(&self, unit: &str, job: Job) -> Result<(), SystemdError> {
        // Listening first, so the signal of a job that ends at once is not missed.
        let mut removed = self.manager.receive_job_removed().await?;
        let path = match job {
            Job::Start => self.manager.start_unit(unit, JOB_MODE).await?,
            Job::Stop => self.manager.stop_unit(unit, JOB_MODE).await?,
        };
        while let Some(signal) = removed.next().await {
            let args = signal.args()?;
            if *args.job() != path {
                continue;
            }
            let result = args.result().clone();
            if result == DONE {
                return Ok(());
            }
            let unit_result = self.service_result(unit).await.ok();
            return Err(SystemdError::Job {
                job,
                unit: unit.to_owned(),
                result,
                unit_result,
            });
        }
        Err(SystemdError::NoJobResult {
            job,
            unit: unit.to_owned(),
        })
    }

    /// Why a service last stopped, to explain a job that failed.
    async fn service_result(&self, unit: &str) -> Result<String, SystemdError> {
        let path = self.manager.load_unit(unit).await?;
        Ok(ServiceProxy::builder(&self.connection)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await?
            .result()
            .await?)
    }
}

/// A job skein-sim asks systemd for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// Starting a unit.
    Start,
    /// Stopping a unit.
    Stop,
}

impl fmt::Display for Job {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Start => "starting",
            Self::Stop => "stopping",
        })
    }
}

/// A unit's `ActiveState` (`org.freedesktop.systemd1(5)`); its text form is systemd's (ADR-094).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum ActiveState {
    /// Started.
    #[strum(to_string = "active")]
    Active,
    /// Reloading its configuration.
    #[strum(to_string = "reloading")]
    Reloading,
    /// Not started, or stopped.
    #[strum(to_string = "inactive")]
    Inactive,
    /// Stopped by a failure.
    #[strum(to_string = "failed")]
    Failed,
    /// Starting.
    #[strum(to_string = "activating")]
    Activating,
    /// Stopping.
    #[strum(to_string = "deactivating")]
    Deactivating,
    /// Being maintained (a clean or freeze operation).
    #[strum(to_string = "maintenance")]
    Maintenance,
    /// Refreshing its mounts or images.
    #[strum(to_string = "refreshing")]
    Refreshing,
}

impl TextForm for ActiveState {
    const WHAT: &'static str = "active state";
}

impl ActiveState {
    /// Whether the unit's processes may be running: any state but stopped.
    #[must_use]
    pub const fn is_running(self) -> bool {
        match self {
            Self::Inactive | Self::Failed => false,
            Self::Active
            | Self::Reloading
            | Self::Activating
            | Self::Deactivating
            | Self::Maintenance
            | Self::Refreshing => true,
        }
    }
}

/// systemd did not do what skein-sim asked.
#[derive(Debug, Error)]
pub enum SystemdError {
    /// The bus, or a reply that is not what the interface says.
    #[error("D-Bus")]
    Bus(#[from] zbus::Error),
    /// A job ended without doing what it was asked.
    #[error("{job} {unit}: job {result}{}", .unit_result.as_ref().map_or_default(|r| format!(" (the service's result: {r})")))]
    Job {
        /// The job.
        job: Job,
        /// The unit.
        unit: String,
        /// The job's result, as systemd names it (`failed`, `timeout`, `dependency`, …).
        result: String,
        /// Why the service stopped, when it is a service.
        unit_result: Option<String>,
    },
    /// The signals ended before the job's.
    #[error("{job} {unit}: no result from systemd")]
    NoJobResult {
        /// The job.
        job: Job,
        /// The unit.
        unit: String,
    },
    /// A state this systemd has and skein-sim does not know.
    #[error("{unit} is in a state skein-sim does not know")]
    UnknownState {
        /// The unit.
        unit: String,
        /// The state's name.
        #[source]
        source: UnknownName,
    },
}

impl SystemdError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Bus(_) => "dbus",
            Self::Job { .. } => "job-failed",
            Self::NoJobResult { .. } => "no-job-result",
            Self::UnknownState { .. } => "unknown-unit-state",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            unit: "wmediumd.service".to_owned(),
            result: "failed".to_owned(),
            unit_result: Some("exit-code".to_owned()),
        };
        assert_eq!(
            error.to_string(),
            "starting wmediumd.service: job failed (the service's result: exit-code)"
        );
    }
}
