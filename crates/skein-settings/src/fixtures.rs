// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The test fixture Nix writes (`nix/checks/rust-fixtures/fixtures.nix`, ADR-077) of the node
//! settings (ADR-220): `checks.rust-fixtures` keeps it equal to the Nix output and
//! `nix run .#update-fixtures` rewrites it. Other crates' tests take it from here (feature
//! `test-util`), or through skein-config's re-export, never by a path into this crate.

/// The reference node's `/etc/skein/defaults.toml`: its node settings, as the skein module writes
/// them (07 §4, ADR-077; the reference node, ADR-085 item 8).
pub const DEFAULTS_TOML: &str = include_str!("../tests/fixtures/defaults.toml");
