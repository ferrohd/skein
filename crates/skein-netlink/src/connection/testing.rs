// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only tests use of this module's types, this crate's and other crates' (feature
//! `test-util`): no binary compiles it.

use std::future::Future;

use tokio_util::task::AbortOnDropHandle;

use super::Connection;

impl<H> Connection<H> {
    /// A connection whose task is `task`, not a socket's: for the tests that watch when the task
    /// ends (feature `test-util`).
    ///
    /// # Panics
    /// Outside a Tokio runtime, whose task it spawns.
    pub fn stand_in(handle: H, task: impl Future<Output = ()> + Send + 'static) -> Self {
        Self {
            handle,
            task: AbortOnDropHandle::new(tokio::spawn(task)),
        }
    }
}
