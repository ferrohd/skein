// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Why the configuration cannot be read (ADR-076): the node settings' error as it reads, or the
//! profiles' or the passphrase's.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::str::FromStr;

use strum::{EnumCount, VariantArray};
use thiserror::Error;

use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::ProfileName;
use skein_profiles::ProfileFileError;
use skein_settings::{SettingsError, SettingsErrorKind};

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

impl HasKind for ConfigError {
    type Kind = ConfigErrorKind;

    /// What failed, as a closed set whose text form is its label in logs, status and metrics
    /// (ADR-216), and which an API body carries (ADR-198): the settings' own kind, or the
    /// profiles'; a file that could not be read is [`SettingsErrorKind::Io`] whichever file it is
    /// (owner decision of 2026-12-31 on #779).
    fn kind(&self) -> ConfigErrorKind {
        match self {
            Self::Settings(e) => ConfigErrorKind::Settings(e.kind()),
            Self::Profiles(_) => ConfigErrorKind::Profiles,
            Self::ProfileNotShipped(_) => ConfigErrorKind::ProfileNotShipped,
            Self::Io { .. } => ConfigErrorKind::Settings(SettingsErrorKind::Io),
        }
    }
}

/// What makes the configuration unreadable: a [`ConfigError`]'s kind, whose text form is its label
/// (the settings' kinds by their own text). The kinds and the labels go one to one, so a kind
/// written as its text reads back as itself. strum derives no text form for a variant with data:
/// [`VARIANTS`](Self::VARIANTS), built from the settings' kinds, is the one list that printing,
/// parsing and the round-trip test take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumCount)]
pub enum ConfigErrorKind {
    /// The node settings' kinds: `defaults.toml` or `node.toml` not valid, a value missing, or a
    /// configuration file that could not be read ([`SettingsErrorKind::Io`], `profiles.json` and
    /// the passphrase file too).
    Settings(SettingsErrorKind),
    /// `profiles.json` does not match the profile types (an image bug).
    Profiles,
    /// The profile is not shipped in the image.
    ProfileNotShipped,
}

impl ConfigErrorKind {
    /// The kinds that nest none, in their order after the settings' in
    /// [`VARIANTS`](Self::VARIANTS).
    const OWN: [Self; 2] = [Self::Profiles, Self::ProfileNotShipped];
}

impl VariantArray for ConfigErrorKind {
    /// The kinds in the order of the variants, `Settings` as every settings kind in theirs. It is
    /// built from [`SettingsErrorKind::VARIANTS`], which strum derives, so no settings kind can be
    /// left out.
    const VARIANTS: &'static [Self] = &{
        // A new kind that nests none fails the build here until it joins `OWN`.
        assert!(
            ConfigErrorKind::OWN.len().saturating_add(1) == <ConfigErrorKind as EnumCount>::COUNT,
            "every kind but `Settings` is in `OWN`"
        );
        let settings = SettingsErrorKind::VARIANTS;
        let mut kinds = [Self::Profiles;
            SettingsErrorKind::VARIANTS
                .len()
                .saturating_add(ConfigErrorKind::OWN.len())];
        let mut i = 0;
        while i < settings.len() {
            kinds[i] = Self::Settings(settings[i]);
            i = i.saturating_add(1);
        }
        let mut j = 0;
        while j < Self::OWN.len() {
            kinds[settings.len().saturating_add(j)] = Self::OWN[j];
            j = j.saturating_add(1);
        }
        kinds
    };
}

// `cargo check` and clippy evaluate `VARIANTS`, and so its assertion, as a build does.
const _: &[ConfigErrorKind] = ConfigErrorKind::VARIANTS;

impl From<ConfigErrorKind> for &'static str {
    fn from(kind: ConfigErrorKind) -> Self {
        match kind {
            ConfigErrorKind::Settings(kind) => kind.into(),
            ConfigErrorKind::Profiles => "profiles-json-invalid",
            ConfigErrorKind::ProfileNotShipped => "profile-not-shipped",
        }
    }
}

impl fmt::Display for ConfigErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str((*self).into())
    }
}

impl FromStr for ConfigErrorKind {
    type Err = UnknownName;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|&kind| <&str>::from(kind) == text)
            .ok_or_else(|| UnknownName::of::<Self>(text))
    }
}

impl TextForm for ConfigErrorKind {
    const WHAT: &'static str = "configuration error";
}
