// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fake systemd, under the medium's and the containers' adapters.

use std::future::Future;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use skein_common::identity::NodeId;
use skein_common::name::UnknownName;

use super::{Call, CallLog};
use crate::testbed::systemd::{ActiveState, Job, JobResult, SystemdError, Unit, Units};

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
        self.listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Makes `call`, which is no job: one the log refuses fails as the bus refuses it.
    fn no_job(&self, call: Call) -> impl Future<Output = Result<(), SystemdError>> + Send + use<> {
        let made = self.log.call(call);
        async move {
            made.await.map_err(|_refused| {
                SystemdError::Bus(zbus::Error::Failure(format!("{call:?} fails")))
            })
        }
    }
}

/// A job that failed.
fn failed(job: Job, unit: Unit) -> SystemdError {
    SystemdError::Job {
        job,
        unit,
        result: JobResult::Failed,
        unit_result: Some("exit-code".to_owned()),
    }
}

impl Units for FakeUnits {
    fn start(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send {
        let made = self.log.call(Call::StartUnit(unit));
        let socket = match unit {
            Unit::Wmediumd => self.socket.clone(),
            Unit::Container(_) => None,
        };
        let listener = Arc::clone(&self.listener);
        async move {
            made.await.map_err(|_refused| failed(Job::Start, unit))?;
            if let Some(socket) = socket {
                let bound = UnixListener::bind(socket).expect("wmediumd's socket");
                *listener.lock().unwrap_or_else(PoisonError::into_inner) = Some(bound);
            }
            Ok(())
        }
    }

    fn stop(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send {
        let made = self.log.call(Call::StopUnit(unit));
        async move { made.await.map_err(|_refused| failed(Job::Stop, unit)) }
    }

    fn state(&self, unit: Unit) -> impl Future<Output = Result<ActiveState, SystemdError>> + Send {
        let answered = self.log.answer(Call::UnitState(unit), self.state);
        async move {
            answered
                .await
                .map_err(|_refused| SystemdError::UnknownState {
                    unit,
                    source: UnknownName::of::<ActiveState>("broken"),
                })
        }
    }

    fn kill_container(
        &self,
        node: NodeId,
    ) -> impl Future<Output = Result<(), SystemdError>> + Send {
        self.no_job(Call::KillContainer(node))
    }

    fn reset_failed(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send {
        self.no_job(Call::ResetFailed(unit))
    }
}
