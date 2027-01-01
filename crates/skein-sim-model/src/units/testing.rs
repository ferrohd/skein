// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::Spacing;

impl Spacing {
    /// A constant of the code; a value out of range fails the build.
    pub(crate) const fn constant(m: f64) -> Self {
        match Self::new(m) {
            Ok(value) => value,
            Err(error) => panic!("{}", error.quantity.into_str()),
        }
    }
}
