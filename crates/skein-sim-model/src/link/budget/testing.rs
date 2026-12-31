// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::Impairment;

impl Impairment {
    /// Nothing: the link as propagation gives it.
    pub(crate) const NONE: Self = Self {
        attenuation: None,
        interference: None,
    };
}
