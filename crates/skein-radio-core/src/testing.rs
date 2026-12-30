// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's values for tests (feature `test-util`), on the reference node's
//! `defaults.toml` and `profiles.json` (`skein_common::fixtures`): node 7 of the mesh `alpha`. A
//! value that is not one panics at the test's line (`#[track_caller]`).

use std::time::Instant;

use skein_common::config::{self, Assessment, Inputs};
use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
use skein_common::regulatory::Regdomain;

use crate::{Desired, Observed, plan};

/// The test node's passphrase file.
pub const PASSPHRASE: &[u8] = b"correct horse battery\n";

/// Another passphrase file.
pub const OTHER_PASSPHRASE: &[u8] = b"zebra quartz plinth\n";

/// `node.toml` of node 7 of the mesh `alpha`, mounted `ground`: both bands run.
pub const GROUND: &str = "[node]\nid = 7\nmounting = \"ground\"\n[mesh]\nname = \"alpha\"\n";

/// `node.toml` of node 7 of the mesh `alpha`, mounted `uas`: `mesh5` is off (05 §3.2).
pub const UAS: &str = "[node]\nid = 7\nmounting = \"uas\"\n[mesh]\nname = \"alpha\"\n";

/// `node.toml` of node 7 of the mesh `alpha`, its mounting unset: `mesh5` is down (05 §5.4).
pub const UNSET: &str = "[node]\nid = 7\n[mesh]\nname = \"alpha\"\n";

/// What `config::assess` gives for this `node.toml` and passphrase file on the reference node.
pub fn assessment(node_toml: &str, passphrase: &[u8]) -> Assessment {
    config::assess(&Inputs {
        defaults_toml: DEFAULTS_TOML,
        node_toml: Some(node_toml),
        passphrase: Some(passphrase),
        profiles_json: PROFILES_JSON,
    })
}

/// The desired state of this `node.toml` with [`PASSPHRASE`].
#[must_use]
pub fn desired(node_toml: &str) -> Desired {
    Desired::from(&assessment(node_toml, PASSPHRASE))
}

/// What the core knows once radiod has applied `desired` from its start, every action done and
/// nothing read.
#[must_use]
pub fn applied(desired: &Desired) -> Observed {
    let mut observed = Observed::at_start();
    let (mesh24, mesh5) = plan(desired, &observed, start()).into_bands();
    observed.record(mesh24.into_actions(), mesh5.into_actions());
    observed
}

/// An instant for a test to start from. `Instant` has no constructor, so this is the tests' one
/// clock read; every other instant of a test is an offset from it. The core never reads one.
#[must_use]
#[expect(
    clippy::disallowed_methods,
    reason = "a test constructor: `std::time::Instant` has no constructor but `now`, and tests only \
              add durations to it and compare, so its value never reaches a decision (ADR-175)"
)]
pub fn start() -> Instant {
    Instant::now()
}

/// The regdomain `code`.
///
/// # Panics
/// If `code` is not two uppercase letters, at the caller's line.
#[track_caller]
#[must_use]
pub fn regdomain(code: &str) -> Regdomain {
    match Regdomain::try_from(code.to_owned()) {
        Ok(regdomain) => regdomain,
        Err(e) => panic!("{e}"),
    }
}
