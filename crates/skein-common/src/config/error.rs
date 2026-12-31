// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Why the configuration cannot be read (ADR-076), and the settings such an error names.

use std::fmt;
use std::io;
use std::path::PathBuf;

use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::node_toml::NodeTomlError;
use crate::name::{TextForm, UnknownName};
use crate::radio::{Band, ProfileName};
use crate::regulatory::ProfileFileError;

/// The configuration cannot be read: both bands stay down (ADR-076).
#[derive(Debug, Error)]
pub enum ConfigError {
    /// `defaults.toml` does not match the schema (an image bug).
    #[error("defaults.toml is not valid")]
    Defaults(#[source] toml::de::Error),
    /// `node.toml` has a syntax error, an unknown key, or a value of the wrong type or range.
    #[error(transparent)]
    Node(#[from] NodeTomlError),
    /// `profiles.json` does not match the profile types (an image bug).
    #[error("profiles.json is not valid")]
    Profiles(#[source] ProfileFileError),
    /// A value that the merged configuration must have is in neither file.
    #[error("{0} is missing from both defaults.toml and node.toml")]
    Missing(Setting),
    /// `[node] profile` names a profile that the image does not ship.
    #[error("profile {0} is not shipped in this image")]
    ProfileNotShipped(ProfileName),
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

impl ConfigError {
    /// Stable, low-cardinality label for logs, status and metrics: its [`ConfigErrorKind`]'s text.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        self.error_kind().into()
    }

    /// What failed, as a closed set (an API body carries it, ADR-198).
    #[must_use]
    pub const fn error_kind(&self) -> ConfigErrorKind {
        match self {
            Self::Defaults(_) => ConfigErrorKind::Defaults,
            Self::Node(_) => ConfigErrorKind::Node,
            Self::Profiles(_) => ConfigErrorKind::Profiles,
            Self::Missing(_) => ConfigErrorKind::Missing,
            Self::ProfileNotShipped(_) => ConfigErrorKind::ProfileNotShipped,
            Self::Io { .. } => ConfigErrorKind::Io,
        }
    }
}

/// What makes the configuration unreadable: a [`ConfigError`]'s kind, whose text form is its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConfigErrorKind {
    /// `defaults.toml` does not match the schema (an image bug).
    #[strum(to_string = "defaults-toml-invalid")]
    Defaults,
    /// `node.toml` is not valid ([`NodeTomlError::kind`] gives the same label until S3.16c, #722,
    /// nests the settings kind under this one).
    #[strum(to_string = "node-toml-invalid")]
    Node,
    /// `profiles.json` does not match the profile types (an image bug).
    #[strum(to_string = "profiles-json-invalid")]
    Profiles,
    /// A value the merged configuration must have is in neither file.
    #[strum(to_string = "config-value-missing")]
    Missing,
    /// The profile is not shipped in the image.
    #[strum(to_string = "profile-not-shipped")]
    ProfileNotShipped,
    /// A file could not be read.
    #[strum(to_string = "config-io")]
    Io,
}

impl TextForm for ConfigErrorKind {
    const WHAT: &'static str = "configuration error";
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
