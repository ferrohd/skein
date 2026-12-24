// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! One run per simhost (ADR-093): a run holds an exclusive lock on a file while it runs. The kernel
//! drops the lock when the process ends, however it ends, so a killed run never blocks the next.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

/// The lock file on simhost.
pub(crate) const LOCK_FILE: &str = "/run/skein-sim/lock";

/// The lock of a run, held until dropped: the proof that this process has simhost's run, which
/// building the testbed and removing an earlier run's leftovers take, and which a testbed that is
/// up borrows (ADR-093 item 5).
#[derive(Debug)]
#[must_use = "the lock is released when dropped"]
pub(crate) struct RunLock {
    _file: File,
}

impl RunLock {
    /// A lock that locks nothing, for the tests on fake ports: its file is `/dev/null`, unlocked.
    #[cfg(test)]
    pub(super) fn fake() -> Self {
        Self {
            _file: File::open("/dev/null").expect("/dev/null"),
        }
    }

    /// Takes the lock on `path`, creating the file and its directory if needed.
    ///
    /// # Errors
    /// [`LockError::Held`] if another process holds it, [`LockError::Io`] if the file cannot be
    /// opened or locked.
    pub(crate) fn acquire(path: &Path) -> Result<Self, LockError> {
        let failed = |source| LockError::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(failed)?;
        }
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)
            .map_err(failed)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(LockError::Held(path.to_owned())),
            Err(TryLockError::Error(e)) => Err(failed(e)),
        }
    }
}

/// The run lock could not be taken.
#[derive(Debug, Error)]
pub enum LockError {
    /// Another run holds it.
    #[error("another skein-sim run is active (it holds {})", .0.display())]
    Held(PathBuf),
    /// The lock file cannot be used.
    #[error("cannot lock {}", path.display())]
    Io {
        /// The lock file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
}

impl LockError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Held(_) => "run-active",
            Self::Io { .. } => "lock-io",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A lock file of this test alone.
    fn lock_path(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("skein-sim-lock-{}-{name}", std::process::id()))
            .join("lock")
    }

    #[test]
    fn a_second_run_is_refused_while_the_first_holds_the_lock_and_allowed_after() {
        let path = lock_path("second");
        let first = RunLock::acquire(&path).expect("free");
        assert!(matches!(RunLock::acquire(&path), Err(LockError::Held(p)) if p == path));
        drop(first);
        let _again = RunLock::acquire(&path).expect("free again");
    }
}
