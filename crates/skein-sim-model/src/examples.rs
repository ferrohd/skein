// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The example scenarios (S2.05a, S2.05b; ADR-091). Other crates' tests take them from here
//! (feature `test-util`), never by a path into this crate, which may move.

use std::path::Path;

/// The directory of the example scenarios: one `<name>.toml` per scenario, and the route files they
/// name in `routes/`.
#[must_use]
pub fn dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/scenarios"))
}
