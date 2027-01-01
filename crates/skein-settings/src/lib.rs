// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The node settings (ADR-085's term; 07 §4, §9; ADR-076, ADR-077): `/etc/skein/defaults.toml`
//! (Nix) and `/persist/skein/node.toml` (the operator's overrides, may be missing), their schema,
//! their merge field by field with `node.toml` winning, and their typed values ([`NodeSettings`]).
//! The service sections stay raw tables, which each service types (ADR-076 item 7) when it reads
//! one ([`NodeSettings::section`]).
//!
//! [`parse`] works on the files' content, [`load`] reads them. Neither reads the mesh passphrase
//! (ADR-076 item 3): every daemon reads the settings, only the validator and gossipd the
//! passphrase. It depends on skein-common's shared types alone (ADR-190 item 2).

use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use skein_common::identity::{Callsign, MeshName, NodeId};
use skein_common::radio::{Band, Mounting, ProfileName};
use skein_common::units::{Db, Dbi, Dbm};
use toml::Value;

mod error;
mod files;
#[cfg(any(test, feature = "test-util"))]
pub mod fixtures;
mod node_toml;
mod table;

pub use error::{
    DefaultsTomlError, RadioKey, SectionError, Setting, SettingsError, SettingsErrorKind,
};
pub use files::{Section, merge_tables};
pub use node_toml::{NodeToml, NodeTomlError};

use files::{DefaultsFile, Merged, NodeFile};

/// `/etc/skein/defaults.toml` (07 §4).
pub const DEFAULTS_PATH: &str = "/etc/skein/defaults.toml";
/// `/persist/skein/node.toml` (07 §9).
pub const NODE_PATH: &str = "/persist/skein/node.toml";

/// Where [`load`] reads the two files. The passphrase is not one of them, so the settings never read
/// it (ADR-076 item 3):
///
/// ```compile_fail,E0560
/// use skein_settings::Paths;
///
/// let paths = Paths {
///     defaults: "/etc/skein/defaults.toml".into(),
///     node: "/persist/skein/node.toml".into(),
///     passphrase: "/persist/skein/mesh-passphrase".into(),
/// };
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// `defaults.toml`.
    pub defaults: PathBuf,
    /// `node.toml`.
    pub node: PathBuf,
}

impl Paths {
    /// The paths on a node.
    #[must_use]
    pub fn standard() -> Self {
        Self {
            defaults: DEFAULTS_PATH.into(),
            node: NODE_PATH.into(),
        }
    }
}

/// The node settings: both files merged field by field, `node.toml` winning. A value may be in
/// neither file; [`profile`](Self::profile) and [`radio`](Self::radio) name the one that is missing.
#[derive(Debug, Clone)]
pub struct NodeSettings(Merged);

impl NodeSettings {
    /// `[node] profile`.
    ///
    /// # Errors
    /// [`SettingsError::Missing`] if neither file sets it.
    pub const fn profile(&self) -> Result<ProfileName, SettingsError> {
        match self.0.node.profile {
            Some(profile) => Ok(profile),
            None => Err(SettingsError::Missing(Setting::Profile)),
        }
    }

    /// `[radio.<band>]`, each of its required values set.
    ///
    /// # Errors
    /// [`SettingsError::Missing`] naming the first required value neither file sets, in the order
    /// of [`RadioKey`].
    pub fn radio(&self, band: Band) -> Result<RadioSettings, SettingsError> {
        let merged = &self.0.radio[band];
        let missing = |key| SettingsError::Missing(Setting::Radio(band, key));
        Ok(RadioSettings {
            switch: merged.switch.ok_or_else(|| missing(RadioKey::Enabled))?,
            antenna_gain: merged
                .antenna_gain_dbi
                .ok_or_else(|| missing(RadioKey::AntennaGainDbi))?,
            feed_loss: merged
                .feed_loss_db
                .ok_or_else(|| missing(RadioKey::FeedLossDb))?,
            tx_request: merged.tx_power_dbm,
        })
    }

    /// `[node] id`; `None` until the node is provisioned (ADR-079).
    #[must_use]
    pub const fn node_id(&self) -> Option<NodeId> {
        self.0.node.id
    }

    /// `[node] callsign`; `None`: CoT uses `skein-N` (B5).
    #[must_use]
    pub const fn callsign(&self) -> Option<&Callsign> {
        self.0.node.callsign.as_ref()
    }

    /// `[node] mounting`; `None` until the operator sets it.
    #[must_use]
    pub const fn mounting(&self) -> Option<Mounting> {
        self.0.node.mounting
    }

    /// `[mesh] name`; `None` until the node is provisioned.
    #[must_use]
    pub const fn mesh_name(&self) -> Option<&MeshName> {
        self.0.mesh.name.as_ref()
    }

    /// A service section, defaults and overrides merged, as the service that owns it reads it:
    /// `T` is the service's type. The section stays a raw table here until its service types it
    /// (ADR-076 item 7), so a service not typed yet reads it as a `toml::Table`.
    ///
    /// # Errors
    /// [`SectionError`] if the section is not a `T`.
    pub fn section<T: DeserializeOwned>(
        &self,
        section: Section,
    ) -> Result<Option<T>, SectionError> {
        self.0
            .sections
            .get(section)
            .map(|table| {
                Value::Table(table.clone())
                    .try_into()
                    .map_err(|source| SectionError::new(section, source))
            })
            .transpose()
    }
}

/// Whether the image runs a band (ADR-077's band switch, `[radio.<band>] enabled` in
/// `defaults.toml`, which `node.toml` cannot set).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BandSwitch {
    /// The band may run, if the checks let it.
    Enabled,
    /// The image disables the band: it stays down (`disabled-in-image`).
    Disabled,
}

impl BandSwitch {
    /// The switch `defaults.toml`'s `enabled` sets.
    const fn of_enabled(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

/// The settings of one band, required after the merge; the antenna data has not passed A6 yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadioSettings {
    switch: BandSwitch,
    antenna_gain: Dbi,
    feed_loss: Db,
    tx_request: Option<Dbm>,
}

impl RadioSettings {
    /// `enabled`, the image's band switch (ADR-077).
    #[must_use]
    pub const fn switch(&self) -> BandSwitch {
        self.switch
    }

    /// `antenna_gain_dbi`.
    #[must_use]
    pub const fn antenna_gain(&self) -> Dbi {
        self.antenna_gain
    }

    /// `feed_loss_db`.
    #[must_use]
    pub const fn feed_loss(&self) -> Db {
        self.feed_loss
    }

    /// `tx_power_dbm`, the operator's request, if any.
    #[must_use]
    pub const fn tx_request(&self) -> Option<Dbm> {
        self.tx_request
    }
}

/// The node settings from the files' content: `defaults.toml`'s, and `node.toml`'s if the node has
/// one (`None` on a fresh node).
///
/// # Errors
/// [`SettingsError::Defaults`] if `defaults.toml` does not match the schema, else
/// [`SettingsError::Node`] if `node.toml` does not.
pub fn parse(defaults_toml: &str, node_toml: Option<&str>) -> Result<NodeSettings, SettingsError> {
    let defaults = DefaultsFile::parse(defaults_toml)
        .map_err(|source| SettingsError::Defaults(DefaultsTomlError(source)))?;
    let overrides = match node_toml {
        Some(text) => NodeFile::parse(text).map_err(NodeTomlError)?,
        None => NodeFile::default(),
    };
    Ok(NodeSettings(Merged::new(defaults, overrides)))
}

/// Reads both files and [`parse`]s them. A missing `node.toml` is a fresh node, not an error.
///
/// # Errors
/// [`SettingsError::Io`] if a file cannot be read, `defaults.toml` first, or `node.toml` is not
/// UTF-8; else [`parse`]'s.
pub fn load(paths: &Paths) -> Result<NodeSettings, SettingsError> {
    let defaults = read_defaults(&paths.defaults)?;
    let node = read_node(&paths.node)?;
    parse(&defaults, node.as_ref().map(NodeBytes::to_str).transpose()?)
}

/// Reads `defaults.toml` at `path`, for [`load`] and for a reader that reads other files between
/// it and `node.toml`.
///
/// # Errors
/// [`SettingsError::Io`] if the file cannot be read.
pub fn read_defaults(path: &Path) -> Result<String, SettingsError> {
    std::fs::read_to_string(path).map_err(|e| io_error(path, e))
}

/// Reads `node.toml` at `path`: `None` if there is none, as on a fresh node. Its bytes come whole,
/// whatever they hold: a reader takes its revision from the same bytes it parses (ADR-182 item 4).
///
/// # Errors
/// [`SettingsError::Io`] if the file exists but cannot be read.
pub fn read_node(path: &Path) -> Result<Option<NodeBytes>, SettingsError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(NodeBytes {
            path: path.to_owned(),
            bytes,
        })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(path, e)),
    }
}

/// `node.toml`'s bytes as [`read_node`] read them, and the file they came from.
#[derive(Debug)]
pub struct NodeBytes {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl NodeBytes {
    /// The bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The text the bytes hold.
    ///
    /// # Errors
    /// [`SettingsError::Io`] (`InvalidData`) if they are not UTF-8.
    pub fn to_str(&self) -> Result<&str, SettingsError> {
        str::from_utf8(&self.bytes)
            .map_err(|e| io_error(&self.path, io::Error::new(io::ErrorKind::InvalidData, e)))
    }
}

fn io_error(path: &Path, source: io::Error) -> SettingsError {
    SettingsError::Io {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests;
