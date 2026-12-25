// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The node configuration (07 §4, §9; 05 §5; ADR-076, ADR-077).
//!
//! Inputs: `/etc/skein/defaults.toml` (Nix), `/persist/skein/node.toml` (operator, may be missing),
//! `/persist/skein/mesh-passphrase` (may be missing) and `/etc/skein/profiles.json` (Nix). [`assess`]
//! works on their content, so the dashboard can check a draft `node.toml` before writing it; [`load`]
//! reads the files. The result is an [`Assessment`]: the validated [`NodeConfig`] and one
//! [`BandVerdict`] per band, or the error that keeps both bands down. [`preview`] gives the
//! verdicts a node would get once its passphrase is in place, without one and holding none.
//!
//! Runtime checks here: A1, A4, A6, A14, A16 (05 §4). Profile data is not re-checked: Nix checked it at
//! build time (ADR-076).

use std::fmt;

use toml::Table;

mod checks;
mod error;
mod files;
mod node_toml;
mod paths;
mod table;
mod values;
mod verdict;

pub use error::{ConfigError, RadioKey, Setting};
pub use files::{Section, merge_tables};
pub use node_toml::{NodeToml, NodeTomlError};
pub use paths::{DEFAULTS_PATH, NODE_PATH, PASSPHRASE_PATH, PROFILES_PATH, Paths, load};
pub use values::{Callsign, Passphrase, PassphraseError};
pub use verdict::{
    BandPlan, BandSettings, BandVerdict, CheckId, DownReason, Ground, LinkProfile, Mesh5Plan,
    Mesh24Plan, MeshCredentials, MissingItem, PassphraseProblem, PlanMesh,
};

use checks::{Checked, Provisioned, band_verdict, mesh5_mounting, mesh24_mounting, provisioning};
use files::{DefaultsFile, Merged, MergedBand, NodeFile, ServiceSections};
use verdict::{Assumed, FromProvisioning};

use crate::identity::{MeshId, MeshName, NodeId};
use crate::regulatory::{Band, Mounting, ProfileName, ShippedProfiles};
use crate::units::{Db, Dbi, Dbm};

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

/// The content of the inputs a [`preview`] reads: [`Inputs`] without the passphrase.
#[derive(Debug, Clone, Copy)]
pub struct PreviewInputs<'a> {
    /// `defaults.toml`.
    pub defaults_toml: &'a str,
    /// `node.toml`; `None` on a fresh node.
    pub node_toml: Option<&'a str>,
    /// `profiles.json`.
    pub profiles_json: &'a str,
}

/// The node configuration after a successful read: settings and one verdict per band. `M` is what
/// a running band's plan has of the mesh ([`PlanMesh`]): its [`MeshCredentials`] from [`assess`],
/// its [`MeshId`] alone from [`preview`].
#[derive(Debug, Clone)]
pub struct NodeConfig<M: PlanMesh = MeshCredentials> {
    profile: ProfileName,
    node_id: Option<NodeId>,
    callsign: Option<Callsign>,
    mounting: Option<Mounting>,
    mesh_name: Option<MeshName>,
    mesh24: BandVerdict<Mesh24Plan<M>>,
    mesh5: BandVerdict<Mesh5Plan<M>>,
    sections: ServiceSections,
}

impl<M: PlanMesh> NodeConfig<M> {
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
    pub const fn mesh24(&self) -> &BandVerdict<Mesh24Plan<M>> {
        &self.mesh24
    }

    /// What `mesh5` may do.
    #[must_use]
    pub const fn mesh5(&self) -> &BandVerdict<Mesh5Plan<M>> {
        &self.mesh5
    }

    /// What `band` may do, as far as every band has it: for code that treats both bands alike.
    pub fn band(&self, band: Band) -> BandVerdict<BandPlan<'_, M>> {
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

/// The outcome of reading the configuration; `M` as in [`NodeConfig`].
#[derive(Debug)]
#[must_use]
pub struct Assessment<M: PlanMesh = MeshCredentials>(Result<NodeConfig<M>, ConfigError>);

impl<M: PlanMesh> Assessment<M> {
    /// The configuration, or why it cannot be read.
    ///
    /// # Errors
    /// [`ConfigError`] when a file cannot be read; both bands are then down.
    pub const fn config(&self) -> Result<&NodeConfig<M>, &ConfigError> {
        self.0.as_ref()
    }

    /// The configuration, or why it cannot be read, for a caller that keeps the error.
    ///
    /// # Errors
    /// [`ConfigError`] when a file cannot be read; both bands are then down.
    pub fn into_config(self) -> Result<NodeConfig<M>, ConfigError> {
        self.0
    }

    /// What `mesh24` may do.
    pub fn mesh24(&self) -> BandVerdict<&Mesh24Plan<M>> {
        match &self.0 {
            Ok(config) => config.mesh24.as_ref(),
            Err(_) => BandVerdict::Down(DownReason::Unreadable),
        }
    }

    /// What `mesh5` may do.
    pub fn mesh5(&self) -> BandVerdict<&Mesh5Plan<M>> {
        match &self.0 {
            Ok(config) => config.mesh5.as_ref(),
            Err(_) => BandVerdict::Down(DownReason::Unreadable),
        }
    }

    /// What `band` may do, as far as every band has it ([`NodeConfig::band`]).
    pub fn band(&self, band: Band) -> BandVerdict<BandPlan<'_, M>> {
        match &self.0 {
            Ok(config) => config.band(band),
            Err(_) => BandVerdict::Down(DownReason::Unreadable),
        }
    }
}

/// Validates the configuration from the content of its files (05 §5, ADR-076, ADR-077).
pub fn assess(inputs: &Inputs<'_>) -> Assessment {
    let &Inputs {
        defaults_toml,
        node_toml,
        passphrase,
        profiles_json,
    } = inputs;
    let passphrase = match passphrase {
        None => Err(PassphraseProblem::NoFile),
        Some(content) => Passphrase::from_file_content(content).map_err(PassphraseProblem::Invalid),
    };
    let files = PreviewInputs {
        defaults_toml,
        node_toml,
        profiles_json,
    };
    Assessment(read(&files, passphrase))
}

/// What [`assess`] would give once the passphrase is in place, for a node that may have none yet
/// (#312): the passphrase, and only it, counts as present; the node ID, the mesh name and every
/// check run as in [`assess`]. A running band's plan has the mesh's [`MeshId`] alone: a preview
/// holds no secret, real or made up, and its plans are not the ones a radio is configured with.
///
/// A preview's plan has no passphrase:
///
/// ```compile_fail,E0599
/// use skein_common::config::{self, BandVerdict, PreviewInputs};
///
/// fn secret(inputs: &PreviewInputs<'_>) {
///     if let BandVerdict::Run(plan) = config::preview(inputs).mesh24() {
///         let _ = plan.mesh().passphrase();
///     }
/// }
/// ```
///
/// and goes nowhere a node's own plan goes:
///
/// ```compile_fail,E0308
/// use skein_common::config::{self, BandPlan, BandVerdict, PreviewInputs};
/// use skein_common::regulatory::Band;
///
/// fn configure(plan: BandPlan<'_>) {}
///
/// fn preview(inputs: &PreviewInputs<'_>) {
///     if let BandVerdict::Run(plan) = config::preview(inputs).band(Band::Mesh24) {
///         configure(plan);
///     }
/// }
/// ```
pub fn preview(inputs: &PreviewInputs<'_>) -> Assessment<MeshId> {
    Assessment(read(inputs, Ok(Assumed)))
}

/// The settings of one band, required after the merge; the antenna data has not passed A6 yet.
struct BandInput {
    enabled: bool,
    antenna_gain: Dbi,
    feed_loss: Db,
    tx_request: Option<Dbm>,
}

fn band_input(band: Band, merged: &MergedBand) -> Result<BandInput, ConfigError> {
    let missing = |key| ConfigError::Missing(Setting::Radio(band, key));
    Ok(BandInput {
        enabled: merged.enabled.ok_or_else(|| missing(RadioKey::Enabled))?,
        antenna_gain: merged
            .antenna_gain_dbi
            .ok_or_else(|| missing(RadioKey::AntennaGainDbi))?,
        feed_loss: merged
            .feed_loss_db
            .ok_or_else(|| missing(RadioKey::FeedLossDb))?,
        tx_request: merged.tx_power_dbm,
    })
}

/// The configuration from the files' content and what the evaluation has of the passphrase: the
/// file's, or [`Assumed`].
fn read<M: FromProvisioning>(
    inputs: &PreviewInputs<'_>,
    passphrase: Result<M::Secret, PassphraseProblem>,
) -> Result<NodeConfig<M>, ConfigError> {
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

fn into_verdict<P>(result: Result<P, DownReason>) -> BandVerdict<P> {
    match result {
        Ok(plan) => BandVerdict::Run(plan),
        Err(reason) => BandVerdict::Down(reason),
    }
}

#[cfg(test)]
mod tests;
