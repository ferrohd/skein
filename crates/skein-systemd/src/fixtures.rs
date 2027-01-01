// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The test fixtures Nix writes (`nix/checks/rust-fixtures/fixtures.nix`, ADR-077):
//! `checks.rust-fixtures` keeps them equal to the Nix output and `nix run .#update-fixtures`
//! rewrites them.

/// `TimeoutStopSec` and `JobTimeoutSec` of `radios.nix`'s `wpa_supplicant@` units, as the reference
/// node has them (ADR-192 item 4).
pub(crate) const WPA_SUPPLICANT_UNIT_JSON: &str =
    include_str!("../tests/fixtures/wpa-supplicant-unit.json");
