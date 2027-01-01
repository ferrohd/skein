// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::ReplyError;

impl ReplyError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Command { .. } => "reply-command",
            Self::Missing { .. } => "attribute-missing",
            Self::Malformed { .. } => "attribute-malformed",
        }
    }
}
