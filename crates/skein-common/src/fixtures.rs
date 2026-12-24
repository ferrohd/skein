// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The test fixtures Nix writes (`nix/fixtures.nix`, ADR-077): `checks.rust-fixtures` keeps them
//! equal to the Nix output and `nix run .#update-fixtures` rewrites them. Other crates' tests take
//! the reference node's configuration from here (feature `test-util`), never by a path into this
//! crate, which may move (ADR-114); the golden vectors are this crate's own.

use std::path::Path;

/// The reference node's `/etc/skein/defaults.toml`: its node settings, as the skein module writes
/// them (07 §4, ADR-077; the reference node, ADR-085 item 8).
pub const DEFAULTS_TOML: &str = include_str!("../tests/fixtures/defaults.toml");

/// The reference node's `/etc/skein/profiles.json`: every shipped regulatory profile, as the skein
/// module writes it (07 §4, ADR-076).
pub const PROFILES_JSON: &str = include_str!("../tests/fixtures/profiles.json");

/// The directory of the fixtures, which serves as a node image's `/etc/skein`: it holds
/// [`DEFAULTS_TOML`] and [`PROFILES_JSON`] under their names on the node.
#[must_use]
pub fn dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
}

/// The cases of the build-time checks on the radio defaults (A6, A16), which the validator replays
/// (T8).
#[cfg(test)]
pub(crate) const RADIO_CASES_JSON: &str = include_str!("../tests/fixtures/radio-cases.json");

/// The power fields of every profile, shipped (`etsi`) and L5 reference data (05 §6), for the
/// tables of the TX power formula (05 §2.3).
#[cfg(test)]
pub(crate) const POWER_LIMITS_JSON: &str = include_str!("../tests/fixtures/power-limits.json");

/// Golden vectors of `chan-seq-v1` from the independent Python reference,
/// `tools/chan-seq-reference` (ADR-078).
#[cfg(test)]
pub(crate) const CHAN_SEQ_V1_JSON: &str = include_str!("../tests/fixtures/chan-seq-v1.json");

/// Golden vectors of the node-ID suggestion `node-id-v1` from the independent Python reference,
/// `tools/node-id-reference` (ADR-079).
#[cfg(test)]
pub(crate) const NODE_ID_V1_JSON: &str = include_str!("../tests/fixtures/node-id-v1.json");
