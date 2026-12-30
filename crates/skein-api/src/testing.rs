// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's values for tests (feature `test-util`): the servers' and the
//! clients' tests build labels, revisions and assessments with these, rather than each with a copy
//! of its own. A value that is not one panics at the test's line (`#[track_caller]`).
//! [`crate::fixtures`] holds the golden JSON.

use skein_common::config::{self, Inputs};
use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};

use crate::Label;
use crate::radiod::{Assessment, Revision};

/// The test nodes' `mesh-passphrase` file: test data, not a secret.
pub const PASSPHRASE: &[u8] = b"correct horse battery\n";

/// The label `text`.
///
/// # Panics
/// If `text` is not a [`Label`], at the caller's line.
#[track_caller]
#[must_use]
pub fn label(text: &str) -> Label {
    match Label::new(text) {
        Ok(label) => label,
        Err(e) => panic!("{e}"),
    }
}

/// The revision `text`.
///
/// # Panics
/// If `text` is not a [`Revision`], at the caller's line.
#[track_caller]
#[must_use]
pub fn revision(text: &str) -> Revision {
    match Revision::try_from(text.to_owned()) {
        Ok(revision) => revision,
        Err(e) => panic!("{e}"),
    }
}

/// What radiod reports of skein-common's reference node (its `defaults.toml` and `profiles.json`,
/// `skein_common::fixtures`) with this `node.toml` and `mesh-passphrase` file, `None` for a file
/// that does not exist: skein-common's [`config::assess`], as a body.
#[must_use]
pub fn reference_node(node_toml: Option<&str>, passphrase: Option<&[u8]>) -> Assessment {
    Assessment::from(&config::assess(&Inputs {
        defaults_toml: DEFAULTS_TOML,
        node_toml,
        passphrase,
        profiles_json: PROFILES_JSON,
    }))
}
