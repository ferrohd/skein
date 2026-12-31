// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::AssertProblem;

impl AssertProblem {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NotANode(_) => "not-a-node",
            Self::NotAFlow { .. } => "not-a-flow",
            Self::NoFlow(_) => "no-flow",
            Self::WrongFlow { .. } => "wrong-flow",
            Self::NotTaken { .. } => "selector-not-taken",
            Self::Needs { .. } => "selector-needed",
            Self::NoEvent(_) => "no-event",
            Self::EventNotTaken { .. } => "event-not-taken",
            Self::NoThresholds(_) => "no-thresholds",
            Self::NotForSamples { .. } => "aggregation-not-for-samples",
            Self::StartsAfterTheEnd(_) => "assert-starts-after-the-end",
            Self::NameTaken(_) => "assert-name-taken",
        }
    }
}
