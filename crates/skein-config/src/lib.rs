// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The validator: the validated node configuration (07 §4, §9; 05 §5; ADR-076, ADR-077; ADR-190
//! item 5), with the TX power formula ([`tx_power`], 05 §2.3), the hashed DFS pair sequence
//! ([`chan_seq`], `chan-seq-v1`), the keystream it shares with the simulator ([`keystream`]) and
//! the node-ID suggestion ([`node_id`], `node-id-v1`).
//!
//! Inputs: `/etc/skein/defaults.toml` (Nix), `/persist/skein/node.toml` (operator, may be
//! missing), `/persist/skein/mesh-passphrase` (may be missing) and `/etc/skein/profiles.json`
//! (Nix). [`assess`] works on their content, so the dashboard can check a draft `node.toml` before
//! writing it; [`load`] reads the files, and gives [`Loaded`]: the assessment and the [`Revision`]
//! of the `node.toml` it read. The result is an [`Assessment`]: the validated [`NodeConfig`] and one
//! [`BandVerdict`] per band, or the error that keeps both bands down.
//! [`preview`] gives the verdicts a node would get once its passphrase is in place, without one and
//! holding none.
//!
//! The two TOML files are the node settings ([`skein_settings`]); the validator adds the
//! profiles and the passphrase, and the checks. Runtime checks here: A1, A4, A6, A14, A16 (05 §4).
//! Profile data is not re-checked: Nix checked it at build time (ADR-076).

use std::fmt;

use skein_common::identity::{Callsign, MeshId, MeshName, NodeId};
use skein_common::radio::{Band, Mounting, PerBand, ProfileName};
use skein_passphrase::{Passphrase, PassphraseProblem, Redacted};
use skein_profiles::{Mesh5Band, Mesh24Band, ShippedProfiles};
use skein_settings::{self as settings, NodeSettings};

pub mod chan_seq;
mod checks;
mod error;
#[cfg(any(test, feature = "test-util"))]
pub mod fixtures;
pub mod keystream;
mod mounting;
pub mod node_id;
mod paths;
mod revision;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
pub mod tx_power;
mod verdict;

pub use error::{ConfigError, ConfigErrorKind};
pub use mounting::Ground;
pub use paths::{Loaded, NodeFile, Paths, load};
pub use revision::{Revision, RevisionError, RevisionErrorKind};
pub use verdict::{
    BandPlan, BandRules, BandSettings, BandVerdict, CheckId, DownReason, DownReasonKind,
    LinkProfile, Mesh5Plan, Mesh24Plan, MeshCredentials, MissingItem, MissingItemKind, Plan,
    PlanMesh, VerdictKind,
};

// `ConfigErrorKind::Settings` nests it, so a caller names it through this crate.
pub use skein_settings::SettingsErrorKind;

use checks::provisioning;
use verdict::{Assumed, FromProvisioning};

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
            .field("passphrase", &passphrase.map(|_| Redacted))
            .field("profiles_json", profiles_json)
            .finish()
    }
}

impl<'a> Inputs<'a> {
    /// The inputs a [`preview`] reads: these without the passphrase.
    const fn files(&self) -> PreviewInputs<'a> {
        let &Self {
            defaults_toml,
            node_toml,
            passphrase: _,
            profiles_json,
        } = self;
        PreviewInputs {
            defaults_toml,
            node_toml,
            profiles_json,
        }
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
    settings: NodeSettings,
    mesh24: BandVerdict<Mesh24Plan<M>>,
    mesh5: BandVerdict<Mesh5Plan<M>>,
}

impl<M: PlanMesh> NodeConfig<M> {
    /// The selected regulatory profile.
    #[must_use]
    pub const fn profile(&self) -> ProfileName {
        self.profile
    }

    /// Configured node ID (`node.toml`, else the image); `None` until the node is provisioned:
    /// no band runs without one (ADR-079). [`crate::node_id::suggest`] proposes a value.
    #[must_use]
    pub const fn node_id(&self) -> Option<NodeId> {
        self.settings.node_id()
    }

    /// Configured callsign; `None`: CoT uses `skein-N` (B5).
    #[must_use]
    pub const fn callsign(&self) -> Option<&Callsign> {
        self.settings.callsign()
    }

    /// Configured mounting; `None` until the operator sets it.
    #[must_use]
    pub const fn mounting(&self) -> Option<Mounting> {
        self.settings.mounting()
    }

    /// Configured mesh name; `None` until the node is provisioned.
    #[must_use]
    pub const fn mesh_name(&self) -> Option<&MeshName> {
        self.settings.mesh_name()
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

    /// The node settings it was read from, as the files have them: among them the service
    /// sections, which each service types (ADR-076 item 7). A band's values come from its
    /// verdict's plan ([`Plan::settings`]), whose antenna data passed A6; these have not.
    #[must_use]
    pub const fn node_settings(&self) -> &NodeSettings {
        &self.settings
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
        self.verdict(|config| config.mesh24.as_ref())
    }

    /// What `mesh5` may do.
    pub fn mesh5(&self) -> BandVerdict<&Mesh5Plan<M>> {
        self.verdict(|config| config.mesh5.as_ref())
    }

    /// What `band` may do, as far as every band has it ([`NodeConfig::band`]).
    pub fn band(&self, band: Band) -> BandVerdict<BandPlan<'_, M>> {
        self.verdict(|config| config.band(band))
    }

    /// The verdict `f` takes from the configuration; down when it cannot be read.
    fn verdict<'a, P>(
        &'a self,
        f: impl FnOnce(&'a NodeConfig<M>) -> BandVerdict<P>,
    ) -> BandVerdict<P> {
        match &self.0 {
            Ok(config) => f(config),
            Err(_) => BandVerdict::Down(DownReason::Unreadable),
        }
    }
}

/// Validates the configuration from the content of its files (05 §5, ADR-076, ADR-077).
pub fn assess(inputs: &Inputs<'_>) -> Assessment {
    let passphrase = match inputs.passphrase {
        None => Err(PassphraseProblem::NoFile),
        Some(content) => Passphrase::from_file_content(content).map_err(PassphraseProblem::Invalid),
    };
    Assessment(read(&inputs.files(), passphrase))
}

/// What [`assess`] would give once the passphrase is in place, for a node that may have none yet
/// (#312): the passphrase, and only it, counts as present; the node ID, the mesh name and every
/// check run as in [`assess`]. A running band's plan has the mesh's [`MeshId`] alone: a preview
/// holds no secret, real or made up, and its plans are not the ones a radio is configured with.
///
/// A preview's plan has no passphrase:
///
/// ```compile_fail,E0599
/// use skein_config::{BandVerdict, PreviewInputs};
///
/// fn secret(inputs: &PreviewInputs<'_>) {
///     if let BandVerdict::Run(plan) = skein_config::preview(inputs).mesh24() {
///         let _ = plan.mesh().passphrase();
///     }
/// }
/// ```
///
/// and goes nowhere a node's own plan goes:
///
/// ```compile_fail,E0308
/// use skein_config::{BandPlan, BandVerdict, PreviewInputs};
/// use skein_common::radio::Band;
///
/// fn configure(plan: BandPlan<'_>) {}
///
/// fn preview(inputs: &PreviewInputs<'_>) {
///     if let BandVerdict::Run(plan) = skein_config::preview(inputs).band(Band::Mesh24) {
///         configure(plan);
///     }
/// }
/// ```
pub fn preview(inputs: &PreviewInputs<'_>) -> Assessment<MeshId> {
    Assessment(read(inputs, Ok(Assumed)))
}

/// The configuration from the files' content and what the evaluation has of the passphrase: the
/// file's, or [`Assumed`].
fn read<M: FromProvisioning>(
    inputs: &PreviewInputs<'_>,
    passphrase: Result<M::Secret, PassphraseProblem>,
) -> Result<NodeConfig<M>, ConfigError> {
    let profiles =
        ShippedProfiles::from_json(inputs.profiles_json).map_err(ConfigError::Profiles)?;
    let settings = settings::parse(inputs.defaults_toml, inputs.node_toml)?;
    let name = settings.profile()?;
    let profile = profiles
        .get(name)
        .ok_or(ConfigError::ProfileNotShipped(name))?;
    let bands = PerBand::new(settings.radio(Band::Mesh24)?, settings.radio(Band::Mesh5)?);

    let provisioning = provisioning(settings.node_id(), settings.mesh_name(), passphrase);
    let link = LinkProfile {
        regdomain: profile.regdomain(),
        security: profile.security(),
        settings: profile.link().clone(),
    };

    let mesh24 = checks::plan::<Mesh24Band, M>(&bands, &provisioning, &settings, profile, &link);
    let mesh5 = checks::plan::<Mesh5Band, M>(&bands, &provisioning, &settings, profile, &link);

    Ok(NodeConfig {
        profile: name,
        settings,
        mesh24: into_verdict(mesh24),
        mesh5: into_verdict(mesh5),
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
