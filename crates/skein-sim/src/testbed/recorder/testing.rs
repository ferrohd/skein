// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::{ByKind, Counted, RecorderError, Tally, ThreadFailure, WorkError};

impl ThreadFailure {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Spawn(_) => "thread",
            Self::Runtime(_) => "runtime",
            Self::Task(_) => "task",
        }
    }
}

impl<W> RecorderError<W> {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet: the run labels
    /// a recorder's failure with [`PlayError::kind`].
    #[must_use]
    pub(crate) fn kind(&self) -> &'static str
    where
        W: WorkError,
    {
        match self {
            Self::Work(e) => e.kind(),
            Self::WriterGone => "rows-writer-gone",
            Self::Rows(e) => e.kind(),
            Self::Thread(e) => e.kind(),
        }
    }
}

impl<E: Counted> Tally<E> {
    /// Each kind's count, by kind: for the tests.
    pub(in crate::testbed) fn counts(&self) -> Vec<(&'static str, u64)> {
        self.kinds
            .iter()
            .map(|(&kind, &(count, _))| (kind, count))
            .collect()
    }
}

impl<E: Counted> ByKind<E> {
    /// Each kind's count, by kind: for the tests.
    pub(in crate::testbed) fn counts(&self) -> Vec<(&'static str, u64)> {
        self.tally.counts()
    }

    /// The ticks since the problems were last logged: for the tests.
    pub(in crate::testbed) const fn ticks(&self) -> u32 {
        self.ticks
    }
}
