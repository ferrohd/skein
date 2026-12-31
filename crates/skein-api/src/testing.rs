// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's values for tests (feature `test-util`): the servers' and the
//! clients' tests build labels and revisions with these, rather than each with a copy of its own.
//! A value that is not one panics at the test's line (`#[track_caller]`). [`crate::fixtures`]
//! holds the golden JSON.

use crate::Label;
use crate::radiod::Revision;

/// The label `text`.
///
/// # Panics
/// If `text` is not a [`Label`], at the caller's line.
#[track_caller]
#[must_use]
pub fn label(text: &str) -> Label {
    match Label::new(text) {
        Ok(label) => label,
        Err(e) => panic!("{e}"),
    }
}

/// The revision `text`.
///
/// # Panics
/// If `text` is not a [`Revision`], at the caller's line.
#[track_caller]
#[must_use]
pub fn revision(text: &str) -> Revision {
    match Revision::try_from(text.to_owned()) {
        Ok(revision) => revision,
        Err(e) => panic!("{e}"),
    }
}
