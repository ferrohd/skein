// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Why the configuration cannot be read (ADR-076): the node settings' error as it reads, or the
//! profiles' or the passphrase's.

use std::io;
use std::path::PathBuf;

use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use crate::name::{TextForm, UnknownName};
use crate::radio::ProfileName;
use crate::regulatory::ProfileFileError;
use crate::settings::SettingsError;

/// The configuration cannot be read: both bands stay down (ADR-076).
#[derive(Debug, Error)]
pub enum ConfigError {
    /// The node settings cannot be read: their error, as it reads (ADR-190 item 8).
    #[error(transparent)]
    Settings(#[from] SettingsError),
    /// `profiles.json` does not match the profile types (an image bug).
    #[error("profiles.json is not valid")]
    Profiles(#[source] ProfileFileError),
    /// `[node] profile` names a profile that the image does not ship.
    #[error("profile {0} is not shipped in this image")]
    ProfileNotShipped(ProfileName),
    /// `profiles.json` or the passphrase file could not be read; the node settings' files give
    /// [`SettingsError::Io`].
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
            Self::Settings(SettingsError::Defaults(_)) => ConfigErrorKind::Defaults,
            Self::Settings(SettingsError::Node(_)) => ConfigErrorKind::Node,
            Self::Profiles(_) => ConfigErrorKind::Profiles,
            Self::Settings(SettingsError::Missing(_)) => ConfigErrorKind::Missing,
            Self::ProfileNotShipped(_) => ConfigErrorKind::ProfileNotShipped,
            Self::Settings(SettingsError::Io { .. }) | Self::Io { .. } => ConfigErrorKind::Io,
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
    ///
    /// [`NodeTomlError::kind`]: crate::settings::NodeTomlError::kind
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
