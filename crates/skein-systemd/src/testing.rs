// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's values for tests (feature `test-util`): a unit name or a bound
//! that is not one panics at the test's line (`#[track_caller]`).

use std::time::Duration;

use super::{Bound, Limit, UnitName};

/// The unit name `text`.
///
/// # Panics
/// If `text` is not a [`UnitName`], at the caller's line.
#[track_caller]
#[must_use]
pub fn unit_name(text: &str) -> UnitName {
    match text.parse() {
        Ok(name) => name,
        Err(e) => panic!("{e}: {}", e.problem),
    }
}

/// The bound of at most `limit` for each command.
///
/// # Panics
/// If `limit` is zero, at the caller's line.
#[track_caller]
#[must_use]
pub const fn within(limit: Duration) -> Bound {
    match Limit::new(limit) {
        Some(limit) => Bound::Within(limit),
        None => panic!("a bound of zero"),
    }
}
