// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the integration tests share: `skein-sim` run as a command, fresh directories of the
//! target's temporary directory for what they hand it, and the files they write there. A test
//! crate that leaves some of it unused says which on its `mod common;`.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside a #[test], which clippy.toml's allow-expect-in-tests does not cover"
)]

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The header of a run's `events.csv`, a file of one run without events, until #471 (S2.39) takes
/// it from the row.
pub(crate) const EVENTS_HEADER: &str =
    "t_s,kind,node,peer,band,late_ms,took_ms,off_s,on_s,links,note\n";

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

/// A scenario file in a fresh directory of the target's temporary directory.
pub(crate) fn scenario_file(test_name: &str, text: &str) -> PathBuf {
    let path = fresh(test_name).join("scenario.toml");
    fs::write(&path, text).expect("test scenario");
    path
}
