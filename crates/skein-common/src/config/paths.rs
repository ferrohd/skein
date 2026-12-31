// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where the four files are on a node, and [`load`], which reads them for [`assess`] (07 §4, §9;
//! ADR-076).

use std::io;
use std::path::{Path, PathBuf};

use super::error::ConfigError;
use super::{Assessment, Inputs, assess};
use crate::passphrase::{self, PASSPHRASE_PATH};
use crate::settings::{self, DEFAULTS_PATH, NODE_PATH};

/// `/etc/skein/profiles.json` (ADR-076).
pub const PROFILES_PATH: &str = "/etc/skein/profiles.json";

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

/// Reads the files and validates them. A missing `node.toml` or passphrase file is a fresh node,
/// not an error; any other read failure keeps both bands down. The files are read in the order
/// `defaults.toml`, `profiles.json`, `node.toml`, passphrase: the first that cannot be read is the
/// error.
pub fn load(paths: &Paths) -> Assessment {
    let read_all = || -> Result<Assessment, ConfigError> {
        let defaults = settings::read_defaults(&paths.defaults)?;
        let profiles = read_text(&paths.profiles)?;
        let node = settings::read_node(&paths.node)?;
        // Wiped once assessed (ADR-115).
        let passphrase =
            passphrase::read(&paths.passphrase).map_err(|e| io_error(&paths.passphrase, e))?;
        Ok(assess(&Inputs {
            defaults_toml: &defaults,
            node_toml: node.as_deref(),
            passphrase: passphrase.as_deref().map(Vec::as_slice),
            profiles_json: &profiles,
        }))
    };
    read_all().unwrap_or_else(|e| Assessment(Err(e)))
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
