// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The test fixtures Nix writes (`nix/checks/rust-fixtures/fixtures.nix`, ADR-077) of the node settings and the
//! validator (ADR-200): `checks.rust-fixtures` keeps them equal to the Nix output and
//! `nix run .#update-fixtures` rewrites them. Other crates' tests take the reference node's
//! `defaults.toml` from here (feature `test-util`), never by a path into this crate; the golden
//! vectors are this crate's own. The profile data's fixtures, `profiles.json` among them, are
//! skein-profiles' (`skein_profiles::fixtures`, ADR-200); this module re-exports `profiles.json`,
//! so that the tests of a crate that uses the validator and not the profile data take the
//! reference node's files from here alone (owner decision of 2026-12-31 on #806).

pub use skein_profiles::fixtures::PROFILES_JSON;

/// The reference node's `/etc/skein/defaults.toml`: its node settings, as the skein module writes
/// them (07 §4, ADR-077; the reference node, ADR-085 item 8).
pub const DEFAULTS_TOML: &str = include_str!("../tests/fixtures/defaults.toml");

/// The cases of the build-time checks on the radio defaults (A6, A16), which the validator replays
/// (T8).
#[cfg(test)]
pub(crate) const RADIO_CASES_JSON: &str = include_str!("../tests/fixtures/radio-cases.json");

/// Golden vectors of `chan-seq-v1` from the independent Python reference,
/// `tools/chan-seq-reference` (ADR-078).
#[cfg(test)]
pub(crate) const CHAN_SEQ_V1_JSON: &str = include_str!("../tests/fixtures/chan-seq-v1.json");

/// Golden vectors of the node-ID suggestion `node-id-v1` from the independent Python reference,
/// `tools/node-id-reference` (ADR-079).
#[cfg(test)]
pub(crate) const NODE_ID_V1_JSON: &str = include_str!("../tests/fixtures/node-id-v1.json");
