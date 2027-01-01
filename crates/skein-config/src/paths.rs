// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where the four files are on a node, and [`load`], which reads them for [`assess`] with
//! `node.toml`'s [`Revision`] (07 §4, §9; ADR-076, ADR-182 item 4).

use std::io;
use std::path::{Path, PathBuf};

use skein_passphrase::{FileContent, PASSPHRASE_PATH};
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

/// One [`load`] of the files: the assessment, and the `node.toml` it read, from the same bytes.
#[derive(Debug)]
#[must_use]
pub struct Loaded {
    assessment: Assessment,
    node_file: NodeFile,
}

/// `node.toml` as [`load`] found it (07 §7.6): what radiod builds ADR-222's `Current` from, for
/// `POST /apply`'s precondition (S3.01w), and the revision `/state` carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeFile {
    /// There is none: a fresh node, or one after a factory reset (ADR-079).
    Absent,
    /// It was read, with the revision of its bytes, whatever they hold, UTF-8 or not, so a client
    /// can replace a file that does not parse with `If-Match` (ADR-182 item 4).
    Read(Revision),
    /// It could not be read, and cannot be told absent: it exists, or its directory cannot be
    /// searched; no revision, and the assessment says why.
    Unreadable,
}

impl NodeFile {
    /// The revision of the file read; none for no file and for one that could not be read.
    #[must_use]
    pub const fn revision(self) -> Option<Revision> {
        match self {
            Self::Read(revision) => Some(revision),
            Self::Absent | Self::Unreadable => None,
        }
    }
}

impl Loaded {
    /// What the configuration lets each band do.
    pub const fn assessment(&self) -> &Assessment {
        &self.assessment
    }

    /// `node.toml` as the load found it: absent, read with its revision, or unreadable.
    #[must_use]
    pub const fn node_file(&self) -> NodeFile {
        self.node_file
    }

    /// The revision of the `node.toml` the assessment was read from, as `/state` carries it: none
    /// while there is none, or it cannot be read ([`NodeFile::revision`]).
    #[must_use]
    pub const fn revision(&self) -> Option<Revision> {
        self.node_file.revision()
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
    let node_file = match &node {
        Ok(Some(bytes)) => NodeFile::Read(Revision::of(bytes.as_bytes())),
        Ok(None) => NodeFile::Absent,
        Err(_) => NodeFile::Unreadable,
    };
    Loaded {
        assessment: read_all(paths, node).unwrap_or_else(|e| Assessment(Err(e))),
        node_file,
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
        passphrase: passphrase.as_ref().map(FileContent::as_bytes),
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
