// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's values for tests (feature `test-util`): the servers' and the
//! clients' tests build revisions, bands down and assessments with these, rather than each with a
//! copy of its own. A value that is not one panics at the test's line (`#[track_caller]`).
//! [`crate::fixtures`] holds the golden JSON.

use skein_config::fixtures::DEFAULTS_TOML;
use skein_config::{self as config, DownReasonKind, Inputs, MissingItemKind};
use skein_profiles::fixtures::PROFILES_JSON;

use crate::radiod::{Assessment, BandState, Down, MissingItems, Revision};

/// The test nodes' `mesh-passphrase` file: test data, not a secret.
pub const PASSPHRASE: &[u8] = b"correct horse battery\n";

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

/// The validator's [`config::assess`] of the reference node (its `defaults.toml` and
/// `profiles.json`, skein-config's and skein-profiles' `fixtures`) with this `node.toml` and
/// `mesh-passphrase` file, `None` for a file that does not exist: what radiod's validator gives,
/// and its core plans from.
///
/// skein-radio-core's `testing::assessment` assesses the same node for files that exist; this one
/// also takes a missing file, as a fresh node has (ADR-079), and the servers' and the clients'
/// tests get it with skein-api's `test-util` alone.
#[must_use = "an assessment is what the bodies and the core are made from"]
pub fn reference_assessment(
    node_toml: Option<&str>,
    passphrase: Option<&[u8]>,
) -> config::Assessment {
    config::assess(&Inputs {
        defaults_toml: DEFAULTS_TOML,
        node_toml,
        passphrase,
        profiles_json: PROFILES_JSON,
    })
}

/// What radiod reports of the reference node with this `node.toml` and `mesh-passphrase` file
/// ([`reference_assessment`]), as a body.
#[must_use]
pub fn reference_node(node_toml: Option<&str>, passphrase: Option<&[u8]>) -> Assessment {
    Assessment::from(&reference_assessment(node_toml, passphrase))
}

/// A band down for `reason`.
///
/// # Panics
/// For `not-provisioned`, whose band lists its items ([`not_provisioned`]), at the caller's line.
#[track_caller]
#[must_use]
pub fn down(reason: DownReasonKind) -> BandState {
    match Down::new(reason) {
        Ok(down) => BandState::Down(down),
        Err(e) => panic!("{e}"),
    }
}

/// A band down because the node lacks `items`.
///
/// # Panics
/// If `items` is empty, or not each once in the order of [`MissingItemKind`]'s variants, at the
/// caller's line.
#[track_caller]
#[must_use]
pub fn not_provisioned(items: &[MissingItemKind]) -> BandState {
    BandState::Down(Down::not_provisioned(missing_items(items)))
}

/// The missing items `items`.
///
/// # Panics
/// If `items` is empty, or not each once in the order of [`MissingItemKind`]'s variants, at the
/// caller's line.
#[track_caller]
#[must_use]
pub fn missing_items(items: &[MissingItemKind]) -> MissingItems {
    match MissingItems::try_from(items.to_vec()) {
        Ok(items) => items,
        Err(e) => panic!("{e}"),
    }
}
