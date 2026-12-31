// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Why the node settings cannot be read (ADR-076), and the settings such an error names.

use std::fmt;
use std::io;
use std::path::PathBuf;

use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::node_toml::NodeTomlError;
use crate::name::{TextForm, UnknownName};
use crate::radio::Band;

/// The node settings cannot be read: both bands stay down (ADR-076).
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
    /// Stable, low-cardinality label for logs, status and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Defaults(_) => "defaults-toml-invalid",
            Self::Node(e) => e.kind(),
            Self::Missing(_) => "config-value-missing",
            Self::Io { .. } => "config-io",
        }
    }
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
