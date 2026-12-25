// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a fake was asked, in order: the recorder under the [`CallLog`], and the transcript of a
//! fake whose calls are its own test module's.
//!
//! [`CallLog`]: super::CallLog

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The calls a fake was asked, in order; its clones share it. The ports' fakes record into the
/// [`CallLog`](super::CallLog) they share, which keeps its calls in one. A fake of a test module's
/// own, whose calls no rule makes fail or wait and whose order across the ports no test looks at,
/// records into one of its own, in a call type of its test's.
#[derive(Debug)]
pub(crate) struct Transcript<C>(Arc<Mutex<Vec<C>>>);

impl<C> Transcript<C> {
    /// Records `call` after the others.
    pub(crate) fn record(&self, call: C) {
        self.locked().push(call);
    }

    /// The calls so far.
    pub(crate) fn calls(&self) -> Vec<C>
    where
        C: Clone,
    {
        self.locked().clone()
    }

    /// The calls, for a look and a change under one lock.
    pub(super) fn locked(&self) -> MutexGuard<'_, Vec<C>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<C> Clone for Transcript<C> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<C> Default for Transcript<C> {
    fn default() -> Self {
        Self(Arc::default())
    }
}
