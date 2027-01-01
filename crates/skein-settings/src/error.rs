// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Why the node settings cannot be read (ADR-076), and the settings such an error names.

use std::fmt;
use std::io;
use std::ops::Range;
use std::path::PathBuf;

use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::Band;
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::files::Section;
use super::node_toml::NodeTomlError;

/// The node settings cannot be read.
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(SettingsErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "What makes the node settings unreadable: a [`SettingsError`]'s kind, its label in logs, \
           status and metrics (ADR-216). Each label is written here alone; the validator's kinds \
           nest these."
)]
pub enum SettingsError {
    /// `defaults.toml` does not match the schema (an image bug).
    #[error("defaults.toml is not valid")]
    #[strum_discriminants(strum(to_string = "defaults-toml-invalid"))]
    Defaults(#[source] DefaultsTomlError),
    /// `node.toml` has a syntax error, an unknown key, or a value of the wrong type or range.
    #[error(transparent)]
    #[strum_discriminants(strum(to_string = "node-toml-invalid"))]
    Node(#[from] NodeTomlError),
    /// A value that the merged configuration must have is in neither file.
    #[error("{0} is missing from both defaults.toml and node.toml")]
    #[strum_discriminants(strum(to_string = "config-value-missing"))]
    Missing(Setting),
    /// A configuration file could not be read.
    #[error("cannot read {}", path.display())]
    #[strum_discriminants(strum(to_string = "config-io"))]
    Io {
        /// The file.
        path: PathBuf,
        /// The cause.
        #[source]
        source: io::Error,
    },
}

impl HasKind for SettingsError {
    type Kind = SettingsErrorKind;

    /// What failed, as a closed set, whose text form is its label in logs, status and metrics
    /// (ADR-216): its discriminant. The validator's `ConfigErrorKind` nests it (ADR-198).
    fn kind(&self) -> SettingsErrorKind {
        self.into()
    }
}

impl TextForm for SettingsErrorKind {
    const WHAT: &'static str = "settings error";
}

/// What is wrong with `defaults.toml`, the cause of [`SettingsError::Defaults`]: the parser's
/// error, kept behind the settings' own type so none of the parser's types is in their API. Only
/// the parse makes one.
#[derive(Debug, Error)]
#[error(transparent)]
pub struct DefaultsTomlError(pub(super) toml::de::Error);

impl DefaultsTomlError {
    /// What is wrong, without its position: for a caller that reports it at its own source.
    #[must_use]
    pub fn message(&self) -> &str {
        self.0.message()
    }

    /// Where in the text, as a byte range, when the parser knows.
    #[must_use]
    pub fn span(&self) -> Option<Range<usize>> {
        self.0.span()
    }
}

/// A service section that is not what its reader takes ([`NodeSettings::section`],
/// [`NodeToml::section`]). No kind: the reader wraps it in its own error, which has one (ADR-216
/// item 1).
///
/// [`NodeSettings::section`]: super::NodeSettings::section
/// [`NodeToml::section`]: super::NodeToml::section
#[derive(Debug, Error)]
#[error("[{section}] is not valid")]
pub struct SectionError {
    section: Section,
    #[source]
    source: toml::de::Error,
}

impl SectionError {
    pub(super) const fn new(section: Section, source: toml::de::Error) -> Self {
        Self { section, source }
    }

    /// The section.
    #[must_use]
    pub const fn section(&self) -> Section {
        self.section
    }

    /// What is wrong.
    #[must_use]
    pub fn message(&self) -> &str {
        self.source.message()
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
