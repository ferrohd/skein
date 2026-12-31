// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the run lock: one run per simhost.

use super::*;

#[test]
fn a_second_run_is_refused_while_the_first_holds_the_lock_and_allowed_after() {
    let tmp = tempfile::tempdir().expect("a directory");
    let path = tmp.path().join("run").join("lock");
    let first = RunLock::acquire(&path).expect("free");
    assert!(matches!(RunLock::acquire(&path), Err(LockError::Held(p)) if p == path));
    drop(first);
    let _again = RunLock::acquire(&path).expect("free again");
}
