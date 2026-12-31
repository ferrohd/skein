// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::SettingsError;

impl SettingsError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NodeId => "settings-node-id",
            Self::UplinkEnabled => "settings-uplink-enabled",
            Self::NotNodeToml(_) => "settings-not-node-toml",
            Self::Unwritable(_) => "settings-unwritable",
        }
    }
}
