// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! [`Supervisor`]: a daemon's long-lived tasks, every one of which runs until the stop; the end of
//! one before it is the daemon's failure (ADR-206).

use std::error::Error;
use std::fmt;
use std::future::{self, Future};
use std::marker::PhantomData;
use std::sync::Arc;

use skein_common::error::{HasKind, Kind};
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::task::JoinError;
use tokio_util::sync::CancellationToken;
use tokio_util::task::JoinMap;
use tracing::Instrument as _;

use crate::Stop;
use crate::task::{Ended, PanicMessage, TaskName};

/// A task's error, kept as the source of its end (`err-source-chain`), whatever its type, and
/// shared, as the first failure is reported to every later ask; with its kind's label, taken
/// while its type was known.
#[derive(Debug)]
struct TaskError {
    cause: TaskCause,
    error: Arc<dyn Error + Send + Sync + 'static>,
}

/// How a task's work ended, and when: the end a supervisor reads from its join.
#[derive(Debug)]
struct WorkEnd {
    result: Result<(), TaskError>,
    finished: Finished,
}

/// When a task's work returned, against the daemon's stop: told in the task as it returns, since
/// its end may be read only after the stop, in the drain (#1005).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Finished {
    /// The stop had not been requested: a work that returns then is the daemon's failure.
    BeforeTheStop,
    /// The stop had been requested.
    AfterTheStop,
}

impl Finished {
    /// When a work that returns now returns, against `stop`.
    fn now(stop: &Stop) -> Self {
        if stop.is_requested() {
            Self::AfterTheStop
        } else {
            Self::BeforeTheStop
        }
    }
}

/// A failed task's own error kind, as its label (ADR-216): its error's `HasKind::Kind`, which its
/// text form names (`bus-gone`), so the daemon's log and metrics tell a reader that lost its bus
/// from one whose netlink socket failed. Only the supervisor makes one, from the kind itself, so
/// no label is built at run time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TaskCause(&'static str);

impl TaskCause {
    /// The label of `kind`.
    pub(crate) fn of<K: Kind>(kind: K) -> Self {
        Self(kind.into())
    }

    /// The label's text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for TaskCause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// A daemon's long-lived tasks (reader tasks, the server, retrying clients), on the daemon's own
/// supervisor: each runs until the stop, and an end before it, an error or a panic is the daemon's
/// failure, which [`ended`](Self::ended) reports with the task's name. The first failure stays
/// reported: every later ask returns it at once, so a daemon that missed it cannot ping again. On
/// tokio-util's `JoinMap` keyed by the tasks' names (ADR-219), which reports each end with its
/// name and, a `JoinSet` underneath, aborts what still runs when dropped, so no task outlives its
/// supervisor (ADR-157 item 4); no `TaskTracker`, which reports no end.
#[derive(Debug)]
pub struct Supervisor {
    tasks: JoinMap<TaskName, WorkEnd>,
    stop: CancellationToken,
    /// The first failure, once seen: the end every later ask returns.
    failed: Option<TaskEnd>,
}

impl Supervisor {
    /// A supervisor with no task yet, and a stop of its own: a daemon's, which only the daemon
    /// makes.
    pub(crate) fn new() -> Self {
        Self {
            tasks: JoinMap::new(),
            stop: CancellationToken::new(),
            failed: None,
        }
    }

    /// The stop its tasks wait for, which [`shut_down`](Self::shut_down) requests.
    #[must_use]
    pub fn stop(&self) -> Stop {
        Stop::of(self.stop.clone())
    }

    /// Runs `task` on this runtime until the stop, in its span (`task{name=…}`). Its error has a
    /// kind ([`HasKind`]), which its end keeps as its [`TaskCause`]; a task that cannot fail
    /// returns `Result<(), !>`.
    ///
    /// # Panics
    /// Outside a tokio runtime, as `tokio::spawn` does; and if a task of this name is on the
    /// supervisor already, running or ended but not yet reported: `JoinMap::spawn` would abort it
    /// without a report, and two tasks of one name are a daemon's bug.
    #[track_caller]
    pub fn spawn<F, Fut, E>(&mut self, name: TaskName, task: F)
    where
        F: FnOnce(Stop) -> Fut,
        Fut: Future<Output = Result<(), E>> + Send + 'static,
        E: HasKind + Send + Sync + 'static,
    {
        assert!(
            !self.tasks.contains_key(&name),
            "a task named {name} is on the supervisor already"
        );
        let stop = self.stop();
        let work = task(stop.clone());
        let shared = async move {
            let result = work.await.map_err(|error| TaskError {
                cause: TaskCause::of(error.kind()),
                error: Arc::new(error),
            });
            WorkEnd {
                result,
                finished: Finished::now(&stop),
            }
        };
        self.tasks.spawn(name, shared.instrument(name.span()));
    }

    /// The first end of a task that is a failure: any end before the stop, an error or a panic.
    /// Pending while every task runs, and while there is none; at once once a failure was seen.
    /// Cancel-safe: a wait dropped loses no end.
    pub async fn ended(&mut self) -> TaskEnd {
        if let Some(end) = &self.failed {
            return end.clone();
        }
        loop {
            let Some((task, joined)) = self.tasks.join_next().await else {
                return future::pending().await;
            };
            if let Some(end) = Self::end_of(task, joined) {
                return self.failed.insert(end).clone();
            }
        }
    }

    /// The proof that every task still runs, for the watchdog's ping (ADR-192 item 1), or the first
    /// end that is a failure: one seen before, or the first of the ends already there.
    pub(crate) fn healthy(&mut self) -> Result<Healthy<'_>, TaskEnd> {
        if let Some(end) = &self.failed {
            return Err(end.clone());
        }
        while let Some((task, joined)) = self.tasks.try_join_next() {
            if let Some(end) = Self::end_of(task, joined) {
                return Err(self.failed.insert(end).clone());
            }
        }
        Ok(Healthy(PhantomData))
    }

    /// Requests the stop and waits for every task to end, however long its cleanup takes: the
    /// unit's `TimeoutStopSec` bounds the drain (ADR-206). Consumes the supervisor, so
    /// nothing is spawned after the stop. A failure seen before the stop stays reported:
    /// [`Drained::SeenBefore`].
    pub async fn shut_down(mut self) -> Drained {
        self.stop.cancel();
        let mut drained = Vec::new();
        while let Some((task, joined)) = self.tasks.join_next().await {
            drained.extend(Self::end_of(task, joined));
        }
        match self.failed.take() {
            Some(first) => Drained::SeenBefore { first, drained },
            None => NonEmpty::try_from_vec(drained).map_or(Drained::Clean, Drained::Failed),
        }
    }

    /// What the end `joined` of `task` is: a failure, or nothing for a task that returned after
    /// the stop.
    fn end_of(task: TaskName, joined: Result<WorkEnd, JoinError>) -> Option<TaskEnd> {
        match Ended::of(joined) {
            Ended::Returned(WorkEnd {
                result: Ok(()),
                finished: Finished::AfterTheStop,
            }) => None,
            Ended::Returned(WorkEnd {
                result: Ok(()),
                finished: Finished::BeforeTheStop,
            }) => Some(TaskEnd::Returned { task }),
            Ended::Returned(WorkEnd {
                result: Err(TaskError { cause, error }),
                ..
            }) => Some(TaskEnd::Failed { task, cause, error }),
            Ended::Panicked(message) => Some(TaskEnd::Panicked { task, message }),
            Ended::Aborted => Some(TaskEnd::Aborted { task }),
        }
    }
}

/// The proof that every task of a [`Supervisor`] still runs, which the watchdog's ping takes
/// (ADR-192 item 1): only [`Supervisor::healthy`] makes one, and it stays in this crate.
#[derive(Debug)]
pub(crate) struct Healthy<'a>(PhantomData<&'a mut Supervisor>);

/// The end of a task that is the daemon's failure.
#[derive(Debug, Clone, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(TaskEndKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`TaskEnd`], without its task: its label in logs and metrics."
)]
pub enum TaskEnd {
    /// It returned before the stop.
    #[error("task {task} returned before the stop")]
    #[strum_discriminants(strum(to_string = "task-returned"))]
    Returned {
        /// The task.
        task: TaskName,
    },
    /// It returned an error.
    #[error("task {task} failed")]
    #[strum_discriminants(strum(to_string = "task-failed"))]
    Failed {
        /// The task.
        task: TaskName,
        /// Its error's kind.
        cause: TaskCause,
        /// Its error.
        #[source]
        error: Arc<dyn Error + Send + Sync + 'static>,
    },
    /// It panicked.
    #[error("task {task} panicked: {message}")]
    #[strum_discriminants(strum(to_string = "task-panicked"))]
    Panicked {
        /// The task.
        task: TaskName,
        /// What the panic said.
        message: PanicMessage,
    },
    /// Its runtime aborted it.
    #[error("task {task} was aborted")]
    #[strum_discriminants(strum(to_string = "task-aborted"))]
    Aborted {
        /// The task.
        task: TaskName,
    },
}

impl TextForm for TaskEndKind {
    const WHAT: &'static str = "task end";
}

impl HasKind for TaskEnd {
    type Kind = TaskEndKind;

    fn kind(&self) -> TaskEndKind {
        self.into()
    }
}

impl TaskEnd {
    /// The task that ended.
    #[must_use]
    pub const fn task(&self) -> TaskName {
        match self {
            Self::Returned { task }
            | Self::Failed { task, .. }
            | Self::Panicked { task, .. }
            | Self::Aborted { task } => *task,
        }
    }

    /// A failed task's own error kind; none for any other end.
    #[must_use]
    pub const fn cause(&self) -> Option<TaskCause> {
        match self {
            Self::Failed { cause, .. } => Some(*cause),
            Self::Returned { .. } | Self::Panicked { .. } | Self::Aborted { .. } => None,
        }
    }
}

/// How the shutdown's drain ended, with every failure the supervisor saw.
#[derive(Debug)]
#[must_use]
pub enum Drained {
    /// Every task ended without an error or a panic, and none failed before the stop.
    Clean,
    /// No task failed before the stop; these failed in the drain, in the order they ended.
    Failed(NonEmpty<TaskEnd>),
    /// A task failed before the stop.
    SeenBefore {
        /// Its end, the one [`Supervisor::ended`] and the pings handed out: the only end the main
        /// loop can hold.
        first: TaskEnd,
        /// The tasks that failed in the drain, in the order they ended.
        drained: Vec<TaskEnd>,
    },
}

#[cfg(test)]
mod tests;
