// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use tokio::sync::mpsc;

use super::{Message, ROWS_IN_FLIGHT, Rows};

impl<R> Rows<R> {
    /// The producers' end of a channel whose other end the caller reads, as the writer would: for
    /// the tests, which read it on their paused clock.
    pub(in crate::testbed) fn channel() -> (Self, mpsc::Receiver<Message<R>>) {
        let (sender, receiver) = mpsc::channel(ROWS_IN_FLIGHT);
        (Self { sender }, receiver)
    }
}
