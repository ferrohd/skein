// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! systemd over D-Bus (ADR-097): skein-sim's own proxy of the parts of `org.freedesktop.systemd1` it
//! uses, and jobs waited for as `systemctl` waits for them. It listens for the manager's
//! `JobRemoved` signals before it asks for the job, then waits for the signal of its job, whose
//! result is `done` only if the unit got where it was sent (for a start, past `ExecStartPost` and,
//! for `Type=notify`, its readiness).

use std::fmt;
use std::pin::pin;

use futures::{Stream, StreamExt as _};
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
        let removed = self.manager.receive_job_removed().await?;
        let path = match job {
            Job::Start => self.manager.start_unit(unit, JOB_MODE).await?,
            Job::Stop => self.manager.stop_unit(unit, JOB_MODE).await?,
        };
        let signals = removed.map(|signal| {
            let args = signal.args()?;
            Ok((args.job().clone(), args.result().clone()))
        });
        job_ended(job, unit, &path, signals, async || {
            self.service_result(unit).await.ok()
        })
        .await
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

/// How `job` of `unit` ended, from the manager's `JobRemoved` signals (`(job, result)`), `path`
/// being the job's object. A job that did not end `done` is explained by `explain`, which is awaited
/// only once the signals are dropped: zbus queues at most 64 messages per stream and its reader
/// waits for room (zbus 6.8, `Connection`), so signals left unread while another reply is awaited
/// hold that reply back, and with it every reply on the connection.
async fn job_ended(
    job: Job,
    unit: &str,
    path: &OwnedObjectPath,
    signals: impl Stream<Item = zbus::Result<(OwnedObjectPath, String)>>,
    explain: impl AsyncFnOnce() -> Option<String>,
) -> Result<(), SystemdError> {
    let result = {
        let mut signals = pin!(signals);
        loop {
            let Some(signal) = signals.next().await else {
                return Err(SystemdError::NoJobResult {
                    job,
                    unit: unit.to_owned(),
                });
            };
            let (ended, result) = signal?;
            if ended == *path {
                break result;
            }
        }
    };
    if result == DONE {
        return Ok(());
    }
    Err(SystemdError::Job {
        job,
        unit: unit.to_owned(),
        result,
        unit_result: explain().await,
    })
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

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
                "wmediumd.service",
                &job_path(42),
                signals(&ended, &dropped),
                async || unreachable!("a job that is done needs no explanation"),
            )
            .await;
            assert_eq!(outcome.map_err(|e| e.kind()), expected, "{ended:?}");
            assert!(dropped.load(Ordering::SeqCst), "{ended:?}: signals dropped");
        }
    }

    #[tokio::test]
    async fn a_failed_job_is_explained_only_once_its_signals_are_dropped() {
        let dropped = Arc::new(AtomicBool::new(false));
        let outcome = job_ended(
            Job::Stop,
            "container@skein-3.service",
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
            (job, unit.as_str(), result.as_str(), unit_result.as_deref()),
            (
                Job::Stop,
                "container@skein-3.service",
                "timeout",
                Some("timeout")
            )
        );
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
