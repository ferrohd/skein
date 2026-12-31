// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::StandardNormal;

impl StandardNormal {
    /// No shadowing.
    pub(crate) const ZERO: Self = Self(0.0);

    /// A given draw, for tests.
    pub(in crate::link) const fn new(value: f64) -> Self {
        Self(value)
    }
}
