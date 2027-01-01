// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where the four files are on a node, and [`load`], which reads them for [`assess`] with
//! `node.toml`'s [`Revision`] (07 §4, §9; ADR-076, ADR-182 item 4).

use std::io;
use std::path::{Path, PathBuf};

use skein_passphrase::PASSPHRASE_PATH;
use skein_profiles::PROFILES_PATH;
use skein_settings::{self as settings, DEFAULTS_PATH, NODE_PATH, NodeBytes, SettingsError};

use super::error::ConfigError;
use super::{Assessment, Inputs, Revision, assess};

/// Where [`load`] reads the four files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// `defaults.toml`.
    pub defaults: PathBuf,
    /// `node.toml`.
    pub node: PathBuf,
    /// `mesh-passphrase`.
    pub passphrase: PathBuf,
    /// `profiles.json`.
    pub profiles: PathBuf,
}

impl Paths {
    /// The paths on a node.
    #[must_use]
    pub fn standard() -> Self {
        Self {
            defaults: DEFAULTS_PATH.into(),
            node: NODE_PATH.into(),
            passphrase: PASSPHRASE_PATH.into(),
            profiles: PROFILES_PATH.into(),
        }
    }
}

/// One [`load`] of the files: the assessment, and the revision of the `node.toml` it read, from the
/// same bytes. None while there is no `node.toml`, or it cannot be read; a `node.toml` that was
/// read has one whatever its bytes hold, UTF-8 or not, so a client can replace a file that does not
/// parse with `If-Match` (ADR-182 item 4).
#[derive(Debug)]
#[must_use]
pub struct Loaded {
    assessment: Assessment,
    revision: Option<Revision>,
}

impl Loaded {
    /// What the configuration lets each band do.
    pub const fn assessment(&self) -> &Assessment {
        &self.assessment
    }

    /// The revision of the `node.toml` the assessment was read from.
    #[must_use]
    pub const fn revision(&self) -> Option<Revision> {
        self.revision
    }

    /// The assessment, for a caller that keeps it alone.
    pub fn into_assessment(self) -> Assessment {
        self.assessment
    }
}

/// Reads the files and validates them. A missing `node.toml` or passphrase file is a fresh node,
/// not an error; any other read failure keeps both bands down. `node.toml` is read once, first, so
/// its revision stands whatever else cannot be read; the first file that cannot be read in the
/// order `defaults.toml`, `profiles.json`, `node.toml`, passphrase is the error.
pub fn load(paths: &Paths) -> Loaded {
    let node = settings::read_node(&paths.node);
    let revision = node
        .as_ref()
        .ok()
        .and_then(Option::as_ref)
        .map(|node| Revision::of(node.as_bytes()));
    Loaded {
        assessment: read_all(paths, node).unwrap_or_else(|e| Assessment(Err(e))),
        revision,
    }
}

/// The assessment of the files at `paths`, `node.toml` as `node` read it.
fn read_all(
    paths: &Paths,
    node: Result<Option<NodeBytes>, SettingsError>,
) -> Result<Assessment, ConfigError> {
    let defaults = settings::read_defaults(&paths.defaults)?;
    let profiles = read_text(&paths.profiles)?;
    let node = node?;
    let node_toml = node.as_ref().map(NodeBytes::to_str).transpose()?;
    // Wiped once assessed (ADR-115).
    let passphrase =
        skein_passphrase::read(&paths.passphrase).map_err(|e| io_error(&paths.passphrase, e))?;
    Ok(assess(&Inputs {
        defaults_toml: &defaults,
        node_toml,
        passphrase: passphrase.as_deref().map(Vec::as_slice),
        profiles_json: &profiles,
    }))
}

fn io_error(path: &Path, source: io::Error) -> ConfigError {
    ConfigError::Io {
        path: path.to_owned(),
        source,
    }
}

fn read_text(path: &Path) -> Result<String, ConfigError> {
    std::fs::read_to_string(path).map_err(|e| io_error(path, e))
}
