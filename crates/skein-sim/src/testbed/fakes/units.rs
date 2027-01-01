// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fake systemd, under the medium's and the containers' adapters.

use std::future::Future;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use skein_common::identity::NodeId;
use skein_common::name::UnknownName;
use skein_systemd::{ActiveState, Job, JobResult, ServiceResult, SystemdError};

use super::{Call, CallLog, Refused};
use crate::testbed::lock;
use crate::testbed::units::{ContainerUnits, MediumUnit, Unit};

/// Fake systemd: its calls go into the log, whose rules make some fail as systemd fails them, and
/// it answers `state` with `state`. A start of wmediumd listens on its socket, as wmediumd's
/// readiness does (ADR-096).
#[derive(Debug, Clone)]
pub(in crate::testbed) struct FakeUnits {
    log: CallLog,
    state: ActiveState,
    socket: Option<PathBuf>,
    listener: Arc<Mutex<Option<UnixListener>>>,
}

impl FakeUnits {
    /// Units in `state`, whose calls go into `log`.
    pub(in crate::testbed) fn new(log: &CallLog, state: ActiveState) -> Self {
        Self {
            log: log.clone(),
            state,
            socket: None,
            listener: Arc::default(),
        }
    }

    /// The same, whose wmediumd listens on `socket` once started.
    pub(in crate::testbed) fn listening_on(self, socket: &Path) -> Self {
        Self {
            socket: Some(socket.to_owned()),
            ..self
        }
    }

    /// The listener of wmediumd's socket, once a start made it.
    pub(in crate::testbed) fn listener(&self) -> Option<UnixListener> {
        lock(&self.listener).take()
    }

    /// Makes `call`, which is no job: one the log refuses fails as the bus refuses it.
    fn no_job(&self, call: Call) -> impl Future<Output = Result<(), SystemdError>> + Send + use<> {
        let made = self.log.call(call);
        async move {
            made.await.map_err(|Refused| {
                SystemdError::Bus(zbus::Error::Failure(format!("{call:?} fails")))
            })
        }
    }
}

/// A job that failed.
fn failed(job: Job, unit: Unit) -> SystemdError {
    SystemdError::Job {
        job,
        unit: unit.into(),
        result: JobResult::Failed,
        unit_result: Some(ServiceResult::ExitCode),
    }
}

impl FakeUnits {
    /// Starts `unit`; a start of wmediumd listens on its socket, if it has one.
    fn start_unit(
        &self,
        unit: Unit,
    ) -> impl Future<Output = Result<(), SystemdError>> + Send + use<> {
        let made = self.log.call(Call::StartUnit(unit));
        let socket = match unit {
            Unit::Wmediumd => self.socket.clone(),
            Unit::Container(_) => None,
        };
        let listener = Arc::clone(&self.listener);
        async move {
            made.await.map_err(|Refused| failed(Job::Start, unit))?;
            if let Some(socket) = socket {
                let bound = UnixListener::bind(socket).expect("wmediumd's socket");
                *lock(&listener) = Some(bound);
            }
            Ok(())
        }
    }

    /// Stops `unit`.
    fn stop_unit(
        &self,
        unit: Unit,
    ) -> impl Future<Output = Result<(), SystemdError>> + Send + use<> {
        let made = self.log.call(Call::StopUnit(unit));
        async move { made.await.map_err(|Refused| failed(Job::Stop, unit)) }
    }
}

impl MediumUnit for FakeUnits {
    fn start(&self) -> impl Future<Output = Result<(), SystemdError>> + Send {
        self.start_unit(Unit::Wmediumd)
    }

    fn stop(&self) -> impl Future<Output = Result<(), SystemdError>> + Send {
        self.stop_unit(Unit::Wmediumd)
    }

    fn state(&self) -> impl Future<Output = Result<ActiveState, SystemdError>> + Send {
        let unit = Unit::Wmediumd;
        let answered = self.log.answer(Call::UnitState(unit), self.state);
        async move {
            answered
                .await
                .map_err(|Refused| SystemdError::UnknownState {
                    unit: unit.into(),
                    source: UnknownName::of::<ActiveState>("broken"),
                })
        }
    }
}

impl ContainerUnits for FakeUnits {
    fn start(&self, node: NodeId) -> impl Future<Output = Result<(), SystemdError>> + Send {
        self.start_unit(Unit::Container(node))
    }

    fn stop(&self, node: NodeId) -> impl Future<Output = Result<(), SystemdError>> + Send {
        self.stop_unit(Unit::Container(node))
    }

    fn kill(&self, node: NodeId) -> impl Future<Output = Result<(), SystemdError>> + Send {
        self.no_job(Call::KillContainer(node))
    }

    fn reset_failed(&self, node: NodeId) -> impl Future<Output = Result<(), SystemdError>> + Send {
        self.no_job(Call::ResetFailed(Unit::Container(node)))
    }
}
