// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fakes and constructors for the daemons' tests (feature `test-util`): a notifier that records
//! each notice with its instant on tokio's clock, a notifier that fails, a daemon with one, and
//! [`supervise`], `run`'s life of a daemon, for a main loop's tests on paused time.

use std::cell::RefCell;
use std::future::Future;
use std::io;
use std::rc::Rc;

use tokio::time::Instant;

use crate::notify::{Notice, Notifier, NotifyError};
use crate::watchdog::WatchdogTimeout;
use crate::{Daemon, Outcome};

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
