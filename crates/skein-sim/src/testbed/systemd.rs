// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! systemd over D-Bus (ADR-097): skein-sim's own proxy of the parts of `org.freedesktop.systemd1` it
//! uses, and jobs waited for as `systemctl` waits for them. It listens for the manager's
//! `JobRemoved` signals before it asks for the job, then waits for the signal of its job, whose
//! result is `done` only if the unit got where it was sent (for a start, past `ExecStartPost` and,
//! for `Type=notify`, its readiness). A node's crash kills its container's init through machined
//! (`org.freedesktop.machine1`'s `KillMachine`), and resets its unit's failed state
//! (`ResetFailedUnit`, ADR-108), which are no jobs. The testbed's adapters use it through the
//! [`Units`] port.

use std::fmt;
use std::future::Future;
use std::pin::pin;

use futures::{Stream, StreamExt as _};
use skein_common::config::NodeId;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedObjectPath};

use super::plan::Netns;

/// The job mode of every job skein-sim asks for: `systemctl`'s default.
const JOB_MODE: &str = "replace";
/// `KillMachine`'s target: the machine's leader, its init, as `machinectl kill --kill-whom=leader`.
const KILL_WHOM: &str = "leader";
/// `SIGKILL`: 9 on every Linux architecture (`signal(7)`).
const SIGKILL: i32 = 9;
/// simhost's wmediumd unit (`nixosModules.simhost`).
const WMEDIUMD_UNIT: &str = "wmediumd.service";
/// NixOS's container template (`nixos-containers.nix`); `container@<name>.service` is a
/// container's.
const CONTAINER_TEMPLATE: &str = "container@";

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

    /// Resets the unit's failed state, and with it its start rate limit.
    fn reset_failed_unit(&self, name: &str) -> zbus::Result<()>;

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
    interface = "org.freedesktop.machine1.Manager",
    default_service = "org.freedesktop.machine1",
    default_path = "/org/freedesktop/machine1"
)]
trait Machines {
    /// Sends `signal` to the machine's processes `whom` names.
    fn kill_machine(&self, name: &str, whom: &str, signal: i32) -> zbus::Result<()>;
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

/// systemd's units, as the testbed's adapters start, stop and look at them (AGENTS.md: external
/// systems behind ports): [`Systemd`] over D-Bus.
pub(crate) trait Units {
    /// Starts `unit` and waits until it has started.
    ///
    /// # Errors
    /// [`SystemdError::Job`] or [`SystemdError::UnknownJobResult`] if the start did not succeed,
    /// or a bus error.
    fn start(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send;

    /// Stops `unit` and waits until it has stopped.
    ///
    /// # Errors
    /// [`SystemdError::Job`] or [`SystemdError::UnknownJobResult`] if the stop did not succeed,
    /// or a bus error.
    fn stop(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send;

    /// The state `unit` is in.
    ///
    /// # Errors
    /// A bus error, or [`SystemdError::UnknownState`] for a state this systemd added.
    fn state(&self, unit: Unit) -> impl Future<Output = Result<ActiveState, SystemdError>> + Send;

    /// Kills every process in `node`'s container at once, waiting for nothing: `SIGKILL` to its
    /// init, whose death takes every other process of its PID namespace. systemd-nspawn, which
    /// runs it, survives it, cleans up and exits; killed itself, it would leave its runtime
    /// directory, and the next boot of the container would refuse to start (measured in the VM
    /// test `sim-power`, 2026-12-22).
    ///
    /// # Errors
    /// A bus error, as when the container does not run.
    fn kill_container(&self, node: NodeId)
    -> impl Future<Output = Result<(), SystemdError>> + Send;

    /// Resets `unit`'s failed state and its start rate limit, as `systemctl reset-failed`.
    ///
    /// # Errors
    /// A bus error.
    fn reset_failed(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send;
}

/// A connection to systemd on the system bus.
#[derive(Debug, Clone)]
pub(crate) struct Systemd {
    connection: Connection,
    manager: ManagerProxy<'static>,
    machines: MachinesProxy<'static>,
}

impl Systemd {
    /// Connects to systemd and subscribes to its signals.
    ///
    /// # Errors
    /// [`SystemdError::Bus`] if the bus cannot be reached.
    pub(crate) async fn connect() -> Result<Self, SystemdError> {
        let connection = Connection::system().await?;
        let manager = ManagerProxy::new(&connection).await?;
        manager.subscribe().await?;
        let machines = MachinesProxy::new(&connection).await?;
        Ok(Self {
            connection,
            manager,
            machines,
        })
    }

    async fn job(&self, unit: Unit, job: Job) -> Result<(), SystemdError> {
        // Listening first, so the signal of a job that ends at once is not missed.
        let removed = self.manager.receive_job_removed().await?;
        let name = unit.to_string();
        let path = match job {
            Job::Start => self.manager.start_unit(&name, JOB_MODE).await?,
            Job::Stop => self.manager.stop_unit(&name, JOB_MODE).await?,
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
    async fn service_result(&self, unit: Unit) -> Result<String, SystemdError> {
        let path = self.manager.load_unit(&unit.to_string()).await?;
        Ok(ServiceProxy::builder(&self.connection)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await?
            .result()
            .await?)
    }
}

impl Units for Systemd {
    async fn start(&self, unit: Unit) -> Result<(), SystemdError> {
        self.job(unit, Job::Start).await
    }

    async fn stop(&self, unit: Unit) -> Result<(), SystemdError> {
        self.job(unit, Job::Stop).await
    }

    async fn state(&self, unit: Unit) -> Result<ActiveState, SystemdError> {
        let path = self.manager.load_unit(&unit.to_string()).await?;
        let state = UnitProxy::builder(&self.connection)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await?
            .active_state()
            .await?;
        state
            .parse()
            .map_err(|source| SystemdError::UnknownState { unit, source })
    }

    async fn kill_container(&self, node: NodeId) -> Result<(), SystemdError> {
        // The template names the machine after its instance (`--machine`): the node's namespace.
        let machine = Netns::Node(node).to_string();
        Ok(self
            .machines
            .kill_machine(&machine, KILL_WHOM, SIGKILL)
            .await?)
    }

    async fn reset_failed(&self, unit: Unit) -> Result<(), SystemdError> {
        Ok(self.manager.reset_failed_unit(&unit.to_string()).await?)
    }
}

/// How `job` of `unit` ended, from the manager's `JobRemoved` signals (`(job, result)`), `path`
/// being the job's object. A job that did not end `done` is explained by `explain`, which is awaited
/// only once the signals are dropped: zbus queues at most 64 messages per stream and its reader
/// waits for room (zbus 6.8, `Connection`), so signals left unread while another reply is awaited
/// hold that reply back, and with it every reply on the connection.
async fn job_ended(
    job: Job,
    unit: Unit,
    path: &OwnedObjectPath,
    signals: impl Stream<Item = zbus::Result<(OwnedObjectPath, String)>>,
    explain: impl AsyncFnOnce() -> Option<String>,
) -> Result<(), SystemdError> {
    let result = {
        let mut signals = pin!(signals);
        loop {
            let Some(signal) = signals.next().await else {
                return Err(SystemdError::NoJobResult { job, unit });
            };
            let (ended, result) = signal?;
            if ended == *path {
                break result;
            }
        }
    };
    match result.parse() {
        Ok(JobResult::Done) => Ok(()),
        Ok(
            result @ (JobResult::Canceled
            | JobResult::Timeout
            | JobResult::Failed
            | JobResult::Dependency
            | JobResult::Skipped
            | JobResult::Invalid
            | JobResult::Assert
            | JobResult::Unsupported
            | JobResult::Collected
            | JobResult::Once
            | JobResult::Frozen
            | JobResult::Concurrency),
        ) => Err(SystemdError::Job {
            job,
            unit,
            result,
            unit_result: explain().await,
        }),
        // Not `done` either: a failure, which says what systemd said.
        Err(source) => Err(SystemdError::UnknownJobResult {
            job,
            unit,
            source,
            unit_result: explain().await,
        }),
    }
}

/// A unit skein-sim starts and stops; it displays as systemd names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// simhost's wmediumd (ADR-096).
    Wmediumd,
    /// A node's container: the instance of NixOS's container template named like the node's
    /// namespace, `container@skein-<N>.service` (ADR-098).
    Container(NodeId),
}

impl fmt::Display for Unit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wmediumd => f.write_str(WMEDIUMD_UNIT),
            Self::Container(node) => {
                write!(f, "{CONTAINER_TEMPLATE}{}.service", Netns::Node(*node))
            }
        }
    }
}

/// How a job ended, as its `JobRemoved` signal says: systemd's `job_result_table` (`src/core/job.c`,
/// v262), of which `org.freedesktop.systemd1(5)` lists the first six. Its text form is systemd's
/// (ADR-094).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum JobResult {
    /// It did what it was asked.
    #[strum(to_string = "done")]
    Done,
    /// Cancelled before it finished.
    #[strum(to_string = "canceled")]
    Canceled,
    /// Its timeout elapsed.
    #[strum(to_string = "timeout")]
    Timeout,
    /// It failed.
    #[strum(to_string = "failed")]
    Failed,
    /// A job it depended on failed.
    #[strum(to_string = "dependency")]
    Dependency,
    /// It did not apply to the unit's state.
    #[strum(to_string = "skipped")]
    Skipped,
    /// A reload of a unit that does not run.
    #[strum(to_string = "invalid")]
    Invalid,
    /// An assertion of the unit did not hold.
    #[strum(to_string = "assert")]
    Assert,
    /// The unit's type is not supported here.
    #[strum(to_string = "unsupported")]
    Unsupported,
    /// Collected: nothing needed it any more.
    #[strum(to_string = "collected")]
    Collected,
    /// The unit was started before and starts only once.
    #[strum(to_string = "once")]
    Once,
    /// The unit is frozen.
    #[strum(to_string = "frozen")]
    Frozen,
    /// The unit's slice reached its concurrency limit.
    #[strum(to_string = "concurrency")]
    Concurrency,
}

impl TextForm for JobResult {
    const WHAT: &'static str = "job result";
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
pub(crate) enum ActiveState {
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
    pub(crate) const fn is_running(self) -> bool {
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
    #[error("{job} {unit}: job {result}{}", explained(.unit_result.as_deref()))]
    Job {
        /// The job.
        job: Job,
        /// The unit.
        unit: Unit,
        /// How it ended: anything but [`JobResult::Done`].
        result: JobResult,
        /// Why the service stopped, as systemd says, when it is a service.
        unit_result: Option<String>,
    },
    /// A job ended with a result this systemd has and skein-sim does not know, which is not `done`.
    #[error("{job} {unit}: a job result skein-sim does not know{}", explained(.unit_result.as_deref()))]
    UnknownJobResult {
        /// The job.
        job: Job,
        /// The unit.
        unit: Unit,
        /// The result's name.
        #[source]
        source: UnknownName,
        /// Why the service stopped, as systemd says, when it is a service.
        unit_result: Option<String>,
    },
    /// The signals ended before the job's.
    #[error("{job} {unit}: no result from systemd")]
    NoJobResult {
        /// The job.
        job: Job,
        /// The unit.
        unit: Unit,
    },
    /// A state this systemd has and skein-sim does not know.
    #[error("{unit} is in a state skein-sim does not know")]
    UnknownState {
        /// The unit.
        unit: Unit,
        /// The state's name.
        #[source]
        source: UnknownName,
    },
}

impl SystemdError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Bus(_) => "dbus",
            Self::Job { .. } => "job-failed",
            Self::UnknownJobResult { .. } => "unknown-job-result",
            Self::NoJobResult { .. } => "no-job-result",
            Self::UnknownState { .. } => "unknown-unit-state",
        }
    }
}

/// What a failed job's message adds: why the service stopped, if systemd said.
fn explained(unit_result: Option<&str>) -> String {
    unit_result.map_or_default(|r| format!(" (the service's result: {r})"))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    fn node(n: u8) -> NodeId {
        NodeId::new(n).expect("test node ID")
    }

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
            Unit::Container(node(3)),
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
                Unit::Container(node(3)),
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
            (Unit::Container(node(7)), "container@skein-7.service"),
            (Unit::Container(node(254)), "container@skein-254.service"),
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
}
