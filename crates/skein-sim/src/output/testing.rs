// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::OutputError;

impl OutputError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NotEmpty(_) => "output-not-empty",
            Self::RouteAtOwnName { .. } => "output-route-at-own-name",
            Self::Io { .. } => "output-failed",
            Self::Record { .. } | Self::Nodes { .. } | Self::Ending(_) | Self::Provenance(_) => {
                "output-record-invalid"
            }
            Self::Plot { .. } | Self::ComparePlot { .. } => "output-plot-failed",
            Self::Columns(_) => "output-columns",
        }
    }
}
