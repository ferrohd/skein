// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Why the node settings cannot be read (ADR-076), and the settings such an error names.

use std::fmt;
use std::io;
use std::path::PathBuf;

use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::Band;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::node_toml::NodeTomlError;

/// The node settings cannot be read.
#[derive(Debug, Error)]
pub enum SettingsError {
    /// `defaults.toml` does not match the schema (an image bug).
    #[error("defaults.toml is not valid")]
    Defaults(#[source] toml::de::Error),
    /// `node.toml` has a syntax error, an unknown key, or a value of the wrong type or range.
    #[error(transparent)]
    Node(#[from] NodeTomlError),
    /// A value that the merged configuration must have is in neither file.
    #[error("{0} is missing from both defaults.toml and node.toml")]
    Missing(Setting),
    /// A file could not be read.
    #[error("cannot read {}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
}

impl SettingsError {
    /// Stable, low-cardinality label for logs, status and metrics: its [`SettingsErrorKind`]'s
    /// text.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        self.error_kind().into()
    }

    /// What failed, as a closed set (the validator's `ConfigErrorKind` nests it, ADR-198).
    #[must_use]
    pub const fn error_kind(&self) -> SettingsErrorKind {
        match self {
            Self::Defaults(_) => SettingsErrorKind::Defaults,
            Self::Node(_) => SettingsErrorKind::Node,
            Self::Missing(_) => SettingsErrorKind::Missing,
            Self::Io { .. } => SettingsErrorKind::Io,
        }
    }
}

/// What makes the node settings unreadable: a [`SettingsError`]'s kind, whose text form is its
/// label. Each label is written here alone; the validator's kinds nest these.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsErrorKind {
    /// `defaults.toml` does not match the schema (an image bug).
    #[strum(to_string = "defaults-toml-invalid")]
    Defaults,
    /// `node.toml` is not valid.
    #[strum(to_string = "node-toml-invalid")]
    Node,
    /// A value the merged configuration must have is in neither file.
    #[strum(to_string = "config-value-missing")]
    Missing,
    /// A configuration file could not be read.
    #[strum(to_string = "config-io")]
    Io,
}

impl TextForm for SettingsErrorKind {
    const WHAT: &'static str = "settings error";
}

/// A value the merged configuration must have. The text form is its key, e.g.
/// `radio.mesh24.enabled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Setting {
    /// `[node] profile`.
    Profile,
    /// A key of `[radio.<band>]`.
    Radio(Band, RadioKey),
}

impl fmt::Display for Setting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Profile => f.write_str("node.profile"),
            Self::Radio(band, key) => write!(f, "radio.{band}.{key}"),
        }
    }
}

/// A key of `[radio.<band>]` that the merged configuration must have. The text form is the key.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RadioKey {
    /// `enabled`, the image's band switch (ADR-077).
    #[strum(to_string = "enabled")]
    Enabled,
    /// `antenna_gain_dbi`.
    #[strum(to_string = "antenna_gain_dbi")]
    AntennaGainDbi,
    /// `feed_loss_db`.
    #[strum(to_string = "feed_loss_db")]
    FeedLossDb,
}

impl TextForm for RadioKey {
    const WHAT: &'static str = "radio key";
}
