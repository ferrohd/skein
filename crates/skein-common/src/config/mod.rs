// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The node configuration (07 §4, §9; 05 §5; ADR-076, ADR-077).
//!
//! Inputs: `/etc/skein/defaults.toml` (Nix), `/persist/skein/node.toml` (operator, may be missing),
//! `/persist/skein/mesh-passphrase` (may be missing) and `/etc/skein/profiles.json` (Nix). [`assess`]
//! works on their content, so the dashboard can check a draft `node.toml` before writing it; [`load`]
//! reads the files. The result is an [`Assessment`]: the validated [`NodeConfig`] and one
//! [`BandVerdict`] per band, or the error that keeps both bands down.
//!
//! Runtime checks here: A1, A4, A6, A14, A16 (05 §4). Profile data is not re-checked: Nix checked it at
//! build time (ADR-076).

use std::fmt;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

mod files;
mod values;
mod verdict;

pub use files::{Section, merge_tables};
pub use values::{Callsign, Passphrase, PassphraseError};
pub use verdict::{
    AntennaFault, BandPlan, BandSettings, BandVerdict, CheckId, DownReason, Ground, LinkProfile,
    Mesh5Plan, Mesh24Plan, MeshCredentials, MissingItem, PassphraseProblem,
};

pub use crate::identity::{NodeId, NodeIdError};

use files::{DefaultsFile, Merged, MergedBand, NodeFile, ServiceSections};
use toml::Table;

use crate::identity::MeshName;
use crate::name::{TextForm, UnknownName};
use crate::non_empty::{NonEmpty, both};
use crate::regulatory::{
    Band, CallsignId, Mounting, Profile, ProfileFileError, ProfileName, ShippedProfiles,
};
use crate::tx_power::{self, TxCeiling};
use crate::units::{Db, Dbi};

/// `/etc/skein/defaults.toml` (07 §4).
pub const DEFAULTS_PATH: &str = "/etc/skein/defaults.toml";
/// `/persist/skein/node.toml` (07 §9).
pub const NODE_PATH: &str = "/persist/skein/node.toml";
/// `/persist/skein/mesh-passphrase` (ADR-076).
pub const PASSPHRASE_PATH: &str = "/persist/skein/mesh-passphrase";
/// `/etc/skein/profiles.json` (ADR-076).
pub const PROFILES_PATH: &str = "/etc/skein/profiles.json";

/// Lowest antenna gain A6 accepts (05 §4).
const A6_MIN_GAIN: Dbi = Dbi::ZERO;
/// Lowest feed loss A6 accepts (05 §4; the formula counts at most 3 dB, ADR-060).
const A6_MIN_FEED_LOSS: Db = Db::ZERO;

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
    /// Stable, low-cardinality label for logs, status and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Defaults(_) => "defaults-toml-invalid",
            Self::Node(e) => e.kind(),
            Self::Profiles(_) => "profiles-json-invalid",
            Self::Missing(_) => "config-value-missing",
            Self::ProfileNotShipped(_) => "profile-not-shipped",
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
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString, IntoStaticStr, VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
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

/// A `node.toml` that the node's parser accepts: known sections and keys, values of the right type
/// and in range (07 §9). The check needs no image, so a tool that writes `node.toml` files (the
/// simulator, ADR-090) can hold one of these for each file it writes. The A-checks need the image's
/// defaults and profiles: they run in [`assess`].
#[derive(Debug, Clone)]
pub struct NodeToml {
    text: String,
    file: NodeFile,
}

impl NodeToml {
    /// Checks `text` with the parser [`assess`] and [`load`] use for `node.toml`.
    ///
    /// # Errors
    /// [`NodeTomlError`] when `text` is not a valid `node.toml`; [`assess`] would find it
    /// unreadable and keep both bands down.
    pub fn parse(text: String) -> Result<Self, NodeTomlError> {
        let file = NodeFile::parse(&text).map_err(NodeTomlError)?;
        Ok(Self { text, file })
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// `[node] mounting`, if the file sets it.
    #[must_use]
    pub const fn mounting(&self) -> Option<Mounting> {
        self.file.mounting()
    }

    /// A service section as the file has it, if it has one; typed by the service that owns it.
    #[must_use]
    pub const fn section(&self, section: Section) -> Option<&Table> {
        self.file.section(section)
    }
}

/// Two files are equal when their texts are: everything else is parsed from the text.
impl PartialEq for NodeToml {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for NodeToml {}

/// A text that is not a valid `node.toml`: what [`NodeToml::parse`] refuses, and the node's own
/// reading of the file ([`ConfigError::Node`]).
#[derive(Debug, Error)]
#[error("node.toml is not valid")]
pub struct NodeTomlError(#[source] toml::de::Error);

impl NodeTomlError {
    /// Stable, low-cardinality label for logs, status and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        "node-toml-invalid"
    }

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

/// The content of the four inputs. `None` for a file that does not exist. `Debug` redacts the
/// passphrase.
#[derive(Clone, Copy)]
pub struct Inputs<'a> {
    /// `defaults.toml`.
    pub defaults_toml: &'a str,
    /// `node.toml`; `None` on a fresh node.
    pub node_toml: Option<&'a str>,
    /// `mesh-passphrase`; `None` on a fresh node.
    pub passphrase: Option<&'a [u8]>,
    /// `profiles.json`.
    pub profiles_json: &'a str,
}

impl fmt::Debug for Inputs<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            defaults_toml,
            node_toml,
            passphrase,
            profiles_json,
        } = self;
        f.debug_struct("Inputs")
            .field("defaults_toml", defaults_toml)
            .field("node_toml", node_toml)
            .field("passphrase", &passphrase.map(|_| values::Redacted))
            .field("profiles_json", profiles_json)
            .finish()
    }
}

/// The node configuration after a successful read: settings and one verdict per band.
#[derive(Debug, Clone)]
pub struct NodeConfig {
    profile: ProfileName,
    node_id: Option<NodeId>,
    callsign: Option<Callsign>,
    mounting: Option<Mounting>,
    mesh_name: Option<MeshName>,
    mesh24: BandVerdict<Mesh24Plan>,
    mesh5: BandVerdict<Mesh5Plan>,
    sections: ServiceSections,
}

impl NodeConfig {
    /// The selected regulatory profile.
    #[must_use]
    pub const fn profile(&self) -> ProfileName {
        self.profile
    }

    /// Configured node ID (`node.toml`, else the image); `None` until the node is provisioned:
    /// no band runs without one (ADR-079). [`crate::identity::suggest`] proposes a value.
    #[must_use]
    pub const fn node_id(&self) -> Option<NodeId> {
        self.node_id
    }

    /// Configured callsign; `None`: CoT uses `skein-N` (B5).
    #[must_use]
    pub const fn callsign(&self) -> Option<&Callsign> {
        self.callsign.as_ref()
    }

    /// Configured mounting; `None` until the operator sets it.
    #[must_use]
    pub const fn mounting(&self) -> Option<Mounting> {
        self.mounting
    }

    /// Configured mesh name; `None` until the node is provisioned.
    #[must_use]
    pub const fn mesh_name(&self) -> Option<&MeshName> {
        self.mesh_name.as_ref()
    }

    /// What `mesh24` may do.
    #[must_use]
    pub const fn mesh24(&self) -> &BandVerdict<Mesh24Plan> {
        &self.mesh24
    }

    /// What `mesh5` may do.
    #[must_use]
    pub const fn mesh5(&self) -> &BandVerdict<Mesh5Plan> {
        &self.mesh5
    }

    /// What `band` may do, as far as every band has it: for code that treats both bands alike.
    pub fn band(&self, band: Band) -> BandVerdict<BandPlan<'_>> {
        match band {
            Band::Mesh24 => self.mesh24.as_ref().map(Mesh24Plan::band_plan),
            Band::Mesh5 => self.mesh5.as_ref().map(Mesh5Plan::band_plan),
        }
    }

    /// A service section, defaults and overrides merged; typed by the service that owns it.
    #[must_use]
    pub const fn section(&self, section: Section) -> Option<&Table> {
        self.sections.get(section)
    }
}

/// The outcome of reading the configuration.
#[derive(Debug)]
#[must_use]
pub struct Assessment(Result<NodeConfig, ConfigError>);

impl Assessment {
    /// The configuration, or why it cannot be read.
    ///
    /// # Errors
    /// [`ConfigError`] when a file cannot be read; both bands are then down.
    pub const fn config(&self) -> Result<&NodeConfig, &ConfigError> {
        self.0.as_ref()
    }

    /// The configuration, or why it cannot be read, for a caller that keeps the error.
    ///
    /// # Errors
    /// [`ConfigError`] when a file cannot be read; both bands are then down.
    pub fn into_config(self) -> Result<NodeConfig, ConfigError> {
        self.0
    }

    /// What `mesh24` may do.
    pub fn mesh24(&self) -> BandVerdict<&Mesh24Plan> {
        match &self.0 {
            Ok(config) => config.mesh24.as_ref(),
            Err(_) => BandVerdict::Down(DownReason::Unreadable),
        }
    }

    /// What `mesh5` may do.
    pub fn mesh5(&self) -> BandVerdict<&Mesh5Plan> {
        match &self.0 {
            Ok(config) => config.mesh5.as_ref(),
            Err(_) => BandVerdict::Down(DownReason::Unreadable),
        }
    }

    /// What `band` may do, as far as every band has it ([`NodeConfig::band`]).
    pub fn band(&self, band: Band) -> BandVerdict<BandPlan<'_>> {
        match &self.0 {
            Ok(config) => config.band(band),
            Err(_) => BandVerdict::Down(DownReason::Unreadable),
        }
    }
}

/// Validates the configuration from the content of its files (05 §5, ADR-076, ADR-077).
pub fn assess(inputs: &Inputs<'_>) -> Assessment {
    Assessment(read(inputs))
}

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
/// not an error; any other read failure keeps both bands down.
pub fn load(paths: &Paths) -> Assessment {
    let read_all = || -> Result<Assessment, ConfigError> {
        let defaults = read_text(&paths.defaults)?;
        let profiles = read_text(&paths.profiles)?;
        let node = read_optional(&paths.node)?
            .map(|bytes| {
                String::from_utf8(bytes).map_err(|e| {
                    io_error(&paths.node, io::Error::new(io::ErrorKind::InvalidData, e))
                })
            })
            .transpose()?;
        let passphrase = read_optional(&paths.passphrase)?;
        Ok(assess(&Inputs {
            defaults_toml: &defaults,
            node_toml: node.as_deref(),
            passphrase: passphrase.as_deref(),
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

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, ConfigError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error(path, e)),
    }
}

/// The settings of one band, required after the merge.
struct BandInput {
    enabled: bool,
    settings: BandSettings,
}

fn band_input(band: Band, merged: &MergedBand) -> Result<BandInput, ConfigError> {
    let missing = |key| ConfigError::Missing(Setting::Radio(band, key));
    Ok(BandInput {
        enabled: merged.enabled.ok_or_else(|| missing(RadioKey::Enabled))?,
        settings: BandSettings {
            antenna_gain: merged
                .antenna_gain_dbi
                .ok_or_else(|| missing(RadioKey::AntennaGainDbi))?,
            feed_loss: merged
                .feed_loss_db
                .ok_or_else(|| missing(RadioKey::FeedLossDb))?,
            tx_request: merged.tx_power_dbm,
        },
    })
}

fn read(inputs: &Inputs<'_>) -> Result<NodeConfig, ConfigError> {
    let profiles =
        ShippedProfiles::from_json(inputs.profiles_json).map_err(ConfigError::Profiles)?;
    let defaults = DefaultsFile::parse(inputs.defaults_toml).map_err(ConfigError::Defaults)?;
    let overrides = match inputs.node_toml {
        Some(text) => NodeFile::parse(text).map_err(NodeTomlError)?,
        None => NodeFile::default(),
    };
    let merged = Merged::new(defaults, overrides);
    let name = merged
        .node
        .profile
        .ok_or(ConfigError::Missing(Setting::Profile))?;
    let profile = profiles
        .get(name)
        .ok_or(ConfigError::ProfileNotShipped(name))?;
    let mesh24 = band_input(Band::Mesh24, &merged.radio[Band::Mesh24])?;
    let mesh5 = band_input(Band::Mesh5, &merged.radio[Band::Mesh5])?;

    let passphrase = match inputs.passphrase {
        None => Err(PassphraseProblem::NoFile),
        Some(content) => Passphrase::from_file_content(content).map_err(PassphraseProblem::Invalid),
    };
    let node = &merged.node;
    let provisioning = provisioning(node.id, merged.mesh.name.as_ref(), passphrase);
    let link = LinkProfile {
        regdomain: profile.regdomain(),
        security: profile.security(),
        settings: profile.link().clone(),
    };

    let mesh24 = band_verdict(
        Band::Mesh24,
        &mesh24,
        &provisioning,
        node,
        profile,
        |mounting| mesh24_mounting(mounting, profile),
    )
    .map(
        |Checked {
             provisioned: Provisioned { node_id, mesh },
             settings,
             tx_ceiling,
             mounting: (),
         }| Mesh24Plan {
            node_id,
            mesh,
            link: link.clone(),
            rules: profile.mesh24().clone(),
            settings,
            tx_ceiling,
        },
    );
    let mesh5 = band_verdict(
        Band::Mesh5,
        &mesh5,
        &provisioning,
        node,
        profile,
        |mounting| mesh5_mounting(mounting, profile),
    )
    .map(
        |Checked {
             provisioned: Provisioned { node_id, mesh },
             settings,
             tx_ceiling,
             mounting: ground,
         }| Mesh5Plan {
            node_id,
            mesh,
            link,
            ground,
            rules: profile.mesh5().clone(),
            settings,
            tx_ceiling,
        },
    );

    Ok(NodeConfig {
        profile: name,
        node_id: node.id,
        callsign: node.callsign.clone(),
        mounting: node.mounting,
        mesh_name: merged.mesh.name.clone(),
        mesh24: into_verdict(mesh24),
        mesh5: into_verdict(mesh5),
        sections: merged.sections,
    })
}

/// What a provisioned node has: everything it needs before a band may transmit (ADR-076, ADR-079).
#[derive(Debug, Clone)]
struct Provisioned {
    node_id: NodeId,
    mesh: MeshCredentials,
}

/// The provisioned items, or every one that is missing, in the order of [`MissingItem`].
fn provisioning(
    node_id: Option<NodeId>,
    mesh_name: Option<&MeshName>,
    passphrase: Result<Passphrase, PassphraseProblem>,
) -> Result<Provisioned, NonEmpty<MissingItem>> {
    let node_id = node_id.ok_or(NonEmpty::new(MissingItem::NodeId));
    let mesh_name = mesh_name.ok_or(NonEmpty::new(MissingItem::MeshName));
    let passphrase = passphrase.map_err(|problem| NonEmpty::new(MissingItem::Passphrase(problem)));
    let ((node_id, name), passphrase) = both(both(node_id, mesh_name), passphrase)?;
    Ok(Provisioned {
        node_id,
        mesh: MeshCredentials {
            id: name.mesh_id(),
            passphrase,
        },
    })
}

fn into_verdict<P>(result: Result<P, DownReason>) -> BandVerdict<P> {
    match result {
        Ok(plan) => BandVerdict::Run(plan),
        Err(reason) => BandVerdict::Down(reason),
    }
}

/// What a band passed: everything its plan needs from the checks, and `W`, what the band's
/// mounting check gives.
struct Checked<W> {
    provisioned: Provisioned,
    settings: BandSettings,
    tx_ceiling: TxCeiling,
    mounting: W,
}

/// The verdict for one band, reasons in the precedence of [`DownReason`]; `mounting` is the band's
/// own mounting check (A1, A4).
fn band_verdict<W>(
    band: Band,
    input: &BandInput,
    provisioning: &Result<Provisioned, NonEmpty<MissingItem>>,
    node: &files::NodeSection,
    profile: &Profile,
    mounting: impl FnOnce(Option<Mounting>) -> Result<W, DownReason>,
) -> Result<Checked<W>, DownReason> {
    if !input.enabled {
        return Err(DownReason::DisabledInImage);
    }
    let provisioned = provisioning
        .as_ref()
        .map_err(|missing| DownReason::NotProvisioned(missing.clone()))?;
    match (profile.callsign_id(), &node.callsign) {
        (CallsignId::Required, None) => return Err(DownReason::CallsignRequired),
        (CallsignId::Required, Some(_)) | (CallsignId::NotRequired, _) => {}
    }
    let mounting = mounting(node.mounting)?;
    let settings = input.settings;
    let negative_gain = settings.antenna_gain < A6_MIN_GAIN;
    let negative_loss = settings.feed_loss < A6_MIN_FEED_LOSS;
    match (negative_gain, negative_loss) {
        (true, true) => return Err(DownReason::Antenna(AntennaFault::NegativeGainAndFeedLoss)),
        (true, false) => return Err(DownReason::Antenna(AntennaFault::NegativeGain)),
        (false, true) => return Err(DownReason::Antenna(AntennaFault::NegativeFeedLoss)),
        (false, false) => {}
    }
    let limits = match band {
        Band::Mesh24 => profile.mesh24().power_limits(),
        Band::Mesh5 => profile.mesh5().power_limits(),
    };
    let tx_ceiling = tx_power::ceiling(
        limits,
        settings.antenna_gain,
        settings.feed_loss,
        settings.tx_request,
    )
    .map_err(DownReason::TxPowerBelowMinimum)?;
    Ok(Checked {
        provisioned: provisioned.clone(),
        settings,
        tx_ceiling,
        mounting,
    })
}

/// A4 for `mesh24`: without a mounting it runs (05 §5.4); with one, the profile's table decides.
const fn mesh24_mounting(mounting: Option<Mounting>, profile: &Profile) -> Result<(), DownReason> {
    match mounting {
        None => Ok(()),
        Some(mounting) if profile.mountings().allows(mounting, Band::Mesh24) => Ok(()),
        Some(mounting) => Err(DownReason::MountingForbids(mounting)),
    }
}

/// A1 and A4 for `mesh5`: it runs on a `ground` node only (05 §5 step 3), and only if the profile's
/// table allows it there. The [`Ground`] it gives is the only way to one.
const fn mesh5_mounting(
    mounting: Option<Mounting>,
    profile: &Profile,
) -> Result<Ground, DownReason> {
    match mounting {
        None => Err(DownReason::MountingUnset),
        // 5470–5725 MHz: "use for UAS ... not permitted" (05 §3.2), whatever a profile's table says.
        Some(Mounting::Uas) => Err(DownReason::MountingForbids(Mounting::Uas)),
        Some(Mounting::Ground) if profile.mountings().allows(Mounting::Ground, Band::Mesh5) => {
            Ok(Ground::new())
        }
        Some(Mounting::Ground) => Err(DownReason::MountingForbids(Mounting::Ground)),
    }
}

#[cfg(test)]
mod tests;
