// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What every integration test crate uses: `skein-sim` run as a command, and fresh directories of
//! the target's temporary directory for what they hand it. What one crate alone uses stays in it,
//! so `dead_code` still finds a helper no crate uses.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside a #[test], which clippy.toml's allow-expect-in-tests does not cover"
)]

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// How a run of `skein-sim` ended.
#[derive(Debug)]
pub(crate) struct Outcome {
    /// Its exit status, or none if a signal ended it.
    pub(crate) code: Option<i32>,
    /// What it wrote to its standard output.
    pub(crate) stdout: String,
    /// What it wrote to its standard error.
    pub(crate) stderr: String,
}

/// Runs `skein-sim` with `args` until it ends.
pub(crate) fn skein_sim(args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Outcome {
    let out = Command::new(env!("CARGO_BIN_EXE_skein-sim"))
        .args(args)
        .output()
        .expect("skein-sim runs");
    Outcome {
        code: out.status.code(),
        stdout: String::from_utf8(out.stdout).expect("UTF-8"),
        stderr: String::from_utf8(out.stderr).expect("UTF-8"),
    }
}

/// A fresh directory of the target's temporary directory, without what an earlier run of the test
/// `test_name` left in it.
pub(crate) fn fresh(test_name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test_name);
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("an earlier run's directory");
    }
    fs::create_dir_all(&dir).expect("test directory");
    dir
}
