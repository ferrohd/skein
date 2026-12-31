// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use std::fs::File;

use super::RunLock;

impl RunLock {
    /// A lock that locks nothing, for the tests on fake ports: its file is `/dev/null`, unlocked.
    pub(in crate::testbed) fn fake() -> Self {
        Self {
            _file: File::open("/dev/null").expect("/dev/null"),
        }
    }
}
