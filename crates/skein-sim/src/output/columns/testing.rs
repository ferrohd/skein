// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use serde::de::DeserializeOwned;

use super::columns;

/// The header of a file of `T` rows, as it is written, without its line's end: for the tests.
///
/// # Panics
/// If `T` names no columns: at the caller's line.
#[track_caller]
pub(crate) fn header<T: DeserializeOwned>() -> String {
    columns::<T>().expect("a record").join(",")
}
