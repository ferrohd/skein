// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only tests use of this module's types, this crate's and other crates' (feature
//! `test-util`): no binary compiles it.

use super::ImageConfig;

#[cfg(test)]
use super::{CountError, SizeError};

#[cfg(test)]
impl SizeError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NotScalable { .. } => "not-scalable",
            Self::Count(CountError::TooFew { .. }) => "too-few-nodes",
            Self::Count(CountError::NoGroupTakesTheRest { .. }) => "no-group-takes-the-rest",
            Self::TooManyTrips { .. } => "too-many-trips",
            Self::Table(error) => error.kind(),
        }
    }
}

impl ImageConfig {
    /// The configuration from its two files' content, for tests (feature `test-util`).
    #[must_use]
    pub const fn new(defaults_toml: String, profiles_json: String) -> Self {
        Self {
            defaults_toml,
            profiles_json,
        }
    }

    /// The reference node's configuration, skein-config's fixtures, which Nix writes (ADR-077; the
    /// reference node, ADR-085 item 8), for tests (feature `test-util`).
    #[must_use]
    pub fn reference() -> Self {
        use skein_config::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
        Self::new(DEFAULTS_TOML.to_owned(), PROFILES_JSON.to_owned())
    }
}
