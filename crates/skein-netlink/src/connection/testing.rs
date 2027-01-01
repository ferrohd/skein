// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only tests use of this module's types, this crate's and other crates' (feature
//! `test-util`): no binary compiles it.

use std::future::Future;

use tokio_util::task::AbortOnDropHandle;

use super::{Connection, Rtnetlink, Task};

impl Task {
    /// A task that runs `work`, not a socket's connection.
    ///
    /// # Panics
    /// Outside a Tokio runtime, whose task it spawns.
    pub(crate) fn stand_in(work: impl Future<Output = ()> + Send + 'static) -> Self {
        Self(AbortOnDropHandle::new(tokio::spawn(work)))
    }
}

impl Connection<Rtnetlink> {
    /// An rtnetlink connection of `handle` whose task is `task`, not the socket's: for the tests
    /// that watch when the task ends (feature `test-util`).
    ///
    /// # Panics
    /// Outside a Tokio runtime, whose task it spawns.
    pub fn stand_in(
        handle: rtnetlink::Handle,
        task: impl Future<Output = ()> + Send + 'static,
    ) -> Self {
        Self {
            handle,
            task: Task::stand_in(task),
        }
    }
}
