// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fakes and constructors for the daemons' tests (feature `test-util`): a notifier that records
//! each notice with its instant on tokio's clock, a notifier that fails, a daemon with one,
//! [`supervise`], `run`'s life of a daemon, for a main loop's tests on paused time; a task's
//! error with its kind, [`BusGone`], and a failed task's end, [`failed`]; and a socket in a
//! temporary directory, with an API served on it (feature `server` too).

use std::cell::RefCell;
use std::future::Future;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use tempfile::TempDir;
use thiserror::Error;
use tokio::time::Instant;

use crate::notify::{Notice, Notifier, NotifyError};
use crate::watchdog::WatchdogTimeout;
use crate::{Daemon, Outcome, SocketPath, TaskCause, TaskEnd, TaskName};

/// A supervised task's error for the daemons' tests: "bus gone", of the kind `bus-gone`, as a
/// reader whose bus went away ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("bus gone")]
pub struct BusGone;

/// The kind of a [`BusGone`].
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BusGoneKind {
    /// [`BusGone`].
    #[strum(to_string = "bus-gone")]
    BusGone,
}

impl TextForm for BusGoneKind {
    const WHAT: &'static str = "test task error";
}

impl HasKind for BusGone {
    type Kind = BusGoneKind;

    fn kind(&self) -> BusGoneKind {
        BusGoneKind::BusGone
    }
}

/// The end of `task` that failed with `error`, with its error's kind as its cause, as a
/// supervisor reports it: for a test that builds a [`TaskEnd`] without running the task.
pub fn failed<E: HasKind + Send + Sync + 'static>(task: TaskName, error: E) -> TaskEnd {
    TaskEnd::Failed {
        task,
        cause: TaskCause::of(error.kind()),
        error: Arc::new(error),
    }
}

/// A notifier that records each notice with its instant; its clones share the record.
#[derive(Debug, Clone, Default)]
pub struct RecordingNotifier(Rc<RefCell<Vec<(Instant, Notice)>>>);

impl RecordingNotifier {
    /// The notices sent so far, in their order.
    #[must_use]
    pub fn notices(&self) -> Vec<(Instant, Notice)> {
        self.0.borrow().clone()
    }
}

impl Notifier for RecordingNotifier {
    fn notify(&self, notice: Notice) -> Result<(), NotifyError> {
        self.0.borrow_mut().push((Instant::now(), notice));
        Ok(())
    }
}

/// A notifier whose every notice fails, as one with no socket to send to.
#[derive(Debug, Clone, Copy, Default)]
pub struct FailingNotifier;

impl Notifier for FailingNotifier {
    fn notify(&self, notice: Notice) -> Result<(), NotifyError> {
        Err(NotifyError::new(
            notice,
            io::Error::from(io::ErrorKind::ConnectionRefused),
        ))
    }
}

/// A daemon with `notifier` and a watchdog of `timeout`, its first ping due now.
#[must_use]
pub fn daemon<N: Notifier>(notifier: N, timeout: WatchdogTimeout) -> Daemon<N> {
    Daemon::new(notifier, timeout, Instant::now())
}

/// `run`'s life of a daemon on this runtime, with `notifier` and a watchdog of `timeout`: `main`
/// runs until it returns, `signal` requesting the stop with `STOPPING=1`, then the supervised tasks
/// are drained. How it ended, for a main loop's tests on paused time (#659).
pub async fn supervise<N, M, E>(
    notifier: N,
    timeout: WatchdogTimeout,
    signal: impl Future<Output = ()>,
    main: M,
) -> Outcome<E>
where
    N: Notifier + Clone,
    M: AsyncFnOnce(&mut Daemon<N>) -> Result<(), E>,
{
    crate::daemon::supervise(notifier, timeout, signal, main).await
}

/// A socket path in a temporary directory of its own, which lives as long as this value.
#[derive(Debug)]
pub struct TempSocket {
    path: SocketPath,
    _dir: TempDir,
}

impl TempSocket {
    /// A socket path in a new temporary directory.
    ///
    /// # Panics
    /// If no temporary directory can be made, or its path is too long for a socket (a test's
    /// `TMPDIR` of over 90 bytes).
    #[must_use]
    #[track_caller]
    #[expect(
        clippy::new_without_default,
        reason = "it makes a directory, which is no default value"
    )]
    pub fn new() -> Self {
        let dir = match tempfile::tempdir() {
            Ok(dir) => dir,
            Err(e) => panic!("a temporary directory: {e}"),
        };
        let path = match SocketPath::try_from(dir.path().join("radiod.sock")) {
            Ok(path) => path,
            Err(e) => panic!("{e}"),
        };
        Self { path, _dir: dir }
    }

    /// The socket's path.
    #[must_use]
    pub const fn path(&self) -> &SocketPath {
        &self.path
    }
}

/// Serves `api` on `socket` as a task until its stop; none of its tasks outlives it.
///
/// # Panics
/// If the socket cannot be bound.
#[cfg(feature = "server")]
pub async fn served(
    api: crate::Api,
    socket: &SocketPath,
) -> crate::Task<Result<(), std::convert::Infallible>> {
    let listening = match api.bind(socket, crate::Access::Inherit).await {
        Ok(listening) => listening,
        Err(e) => panic!("{e}"),
    };
    crate::Task::spawn(crate::TaskName::new("server"), async move |stop| {
        listening.serve(stop).await
    })
}
