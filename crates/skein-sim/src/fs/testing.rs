// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

/// The mode of the file at `path`: its permission bits, with setuid, setgid and sticky, as the
/// tests compare them.
///
/// # Panics
/// If `path` has no metadata.
pub(crate) fn mode_of(path: &Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o7777
}
