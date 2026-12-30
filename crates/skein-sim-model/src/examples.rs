// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The example scenarios (S2.05a, S2.05b; ADR-091) and comparison files (ADR-173). Other crates'
//! tests take them from here (feature `test-util`), never by a path into this crate, which may
//! move.

use std::path::Path;

/// The directory of the example scenarios: one `<name>.toml` per scenario, and the route files they
/// name in `routes/`.
#[must_use]
pub fn dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/scenarios"))
}

/// The directory of the example comparison files: one `<name>.toml` per comparison, beside the
/// scenario files of its variants.
#[must_use]
pub fn comparisons_dir() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/comparisons"))
}
