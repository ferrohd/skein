// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the crate's shared constants.

use super::*;

#[test]
fn version_is_semver_like() {
    assert_eq!(VERSION.split('.').count(), 3);
}
