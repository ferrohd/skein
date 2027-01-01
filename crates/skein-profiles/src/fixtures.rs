// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The test fixtures Nix writes (`nix/checks/rust-fixtures/fixtures.nix`, ADR-077) of the profile data (ADR-200):
//! `checks.rust-fixtures` keeps them equal to the Nix output and `nix run .#update-fixtures`
//! rewrites them. Other crates' tests take them from here (feature `test-util`), never by a path
//! into this crate.

/// The reference node's `/etc/skein/profiles.json`: every shipped regulatory profile, as the skein
/// module writes it (07 §4, ADR-076).
pub const PROFILES_JSON: &str = include_str!("../tests/fixtures/profiles.json");

/// The power fields of every profile, shipped (`etsi`) and L5 reference data (05 §6), for the
/// tables of the TX power formula (05 §2.3).
pub const POWER_LIMITS_JSON: &str = include_str!("../tests/fixtures/power-limits.json");
