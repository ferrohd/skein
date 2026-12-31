// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fakes and constructors for the daemons' tests (feature `test-util`): a notifier that records
//! each notice with its instant on tokio's clock, a notifier that fails, and a daemon with one.

use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use tokio::time::Instant;

use crate::Daemon;
use crate::notify::{Notice, Notifier, NotifyError};
use crate::watchdog::WatchdogTimeout;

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
