// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's values for tests (feature `test-util`): a unit name that is not
//! one panics at the test's line (`#[track_caller]`).

use super::UnitName;

/// The unit name `text`.
///
/// # Panics
/// If `text` is not a [`UnitName`], at the caller's line.
#[track_caller]
#[must_use]
pub(crate) fn unit_name(text: &str) -> UnitName {
    match text.parse() {
        Ok(name) => name,
        Err(e) => panic!("{e}: {}", e.problem()),
    }
}
