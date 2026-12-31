// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use std::path::PathBuf;

use tokio::net::UnixStream;

use super::Wserver;

impl Wserver {
    /// A connection over `stream`, for tests that need one but send nothing.
    pub(in crate::testbed) fn over(stream: UnixStream) -> Self {
        Self {
            socket: PathBuf::from("test"),
            stream,
        }
    }
}
