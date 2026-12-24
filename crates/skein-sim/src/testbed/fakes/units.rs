// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fake systemd, under the medium's and the containers' adapters.

use std::future::{Future, ready};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use skein_common::identity::NodeId;
use skein_common::name::UnknownName;

use crate::testbed::systemd::{ActiveState, Job, JobResult, SystemdError, Unit, Units};

/// Each call to systemd's units, and which watched files existed when it was made.
pub(in crate::testbed) type Seen = Vec<(UnitCall, Vec<bool>)>;

/// A call to systemd's units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::testbed) enum UnitCall {
    Start(Unit),
    Stop(Unit),
    State(Unit),
    KillContainer(NodeId),
    ResetFailed(Unit),
}

/// Fake systemd: it records every call with which of its `watched` files existed when the call was
/// made, answers `state` with `state`, and fails the calls it is told to. A start of wmediumd
/// listens on its socket, as wmediumd's readiness does (ADR-096).
#[derive(Debug, Clone)]
pub(in crate::testbed) struct FakeUnits {
    log: Arc<Mutex<Seen>>,
    watched: Arc<Vec<PathBuf>>,
    state: ActiveState,
    failing: Arc<Vec<UnitCall>>,
    socket: Option<PathBuf>,
    listener: Arc<Mutex<Option<UnixListener>>>,
}

impl FakeUnits {
    /// Units in `state`, recording whether each of `watched` exists at each call.
    pub(in crate::testbed) fn new(
        state: ActiveState,
        watched: impl IntoIterator<Item = PathBuf>,
    ) -> Self {
        Self {
            log: Arc::default(),
            watched: Arc::new(watched.into_iter().collect()),
            state,
            failing: Arc::default(),
            socket: None,
            listener: Arc::default(),
        }
    }

    /// The same, whose `failing` calls fail.
    pub(in crate::testbed) fn failing(self, failing: impl IntoIterator<Item = UnitCall>) -> Self {
        Self {
            failing: Arc::new(failing.into_iter().collect()),
            ..self
        }
    }

    /// The same, whose wmediumd listens on `socket` once started.
    pub(in crate::testbed) fn listening_on(self, socket: &Path) -> Self {
        Self {
            socket: Some(socket.to_owned()),
            ..self
        }
    }

    /// The calls so far, and which watched files existed at each.
    pub(in crate::testbed) fn seen(&self) -> Seen {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The calls so far.
    pub(in crate::testbed) fn calls(&self) -> Vec<UnitCall> {
        self.seen().into_iter().map(|(call, _)| call).collect()
    }

    /// The listener of wmediumd's socket, once a start made it.
    pub(in crate::testbed) fn listener(&self) -> Option<UnixListener> {
        self.listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn record(&self, call: UnitCall) -> Result<(), SystemdError> {
        let existing = self.watched.iter().map(|path| path.exists()).collect();
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((call, existing));
        if !self.failing.contains(&call) {
            return Ok(());
        }
        Err(match call {
            UnitCall::Start(unit) => failed(Job::Start, unit),
            UnitCall::Stop(unit) => failed(Job::Stop, unit),
            UnitCall::State(unit) => SystemdError::UnknownState {
                unit,
                source: UnknownName::of::<ActiveState>("broken"),
            },
            UnitCall::KillContainer(_) | UnitCall::ResetFailed(_) => {
                SystemdError::Bus(zbus::Error::Failure(format!("{call:?} fails")))
            }
        })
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
        let started = self.record(UnitCall::Start(unit));
        if let (Ok(()), Unit::Wmediumd, Some(socket)) = (&started, unit, &self.socket) {
            let listener = UnixListener::bind(socket).expect("wmediumd's socket");
            *self.listener.lock().unwrap_or_else(PoisonError::into_inner) = Some(listener);
        }
        ready(started)
    }

    fn stop(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send {
        ready(self.record(UnitCall::Stop(unit)))
    }

    fn state(&self, unit: Unit) -> impl Future<Output = Result<ActiveState, SystemdError>> + Send {
        let state = self.state;
        ready(self.record(UnitCall::State(unit)).map(|()| state))
    }

    fn kill_container(
        &self,
        node: NodeId,
    ) -> impl Future<Output = Result<(), SystemdError>> + Send {
        ready(self.record(UnitCall::KillContainer(node)))
    }

    fn reset_failed(&self, unit: Unit) -> impl Future<Output = Result<(), SystemdError>> + Send {
        ready(self.record(UnitCall::ResetFailed(unit)))
    }
}
