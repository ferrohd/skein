// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The runtime checks of one band (05 §4: A1, A4, A6, A14, A16) and the provisioning every band
//! needs (ADR-076, ADR-079). A6 is [`Antenna::new`], the only way to the antenna data the TX power
//! formula takes. Profile data is not re-checked: Nix checked it at build time (ADR-076).

use skein_common::identity::{MeshName, NodeId};
use skein_common::non_empty::{NonEmpty, both};
use skein_common::radio::{Mounting, PerBand};
use skein_passphrase::PassphraseProblem;
use skein_profiles::{CallsignId, Mesh5Band, Mesh24Band, Profile};
use skein_settings::{BandSwitch, NodeSettings, RadioSettings};

use super::mounting;
use super::verdict::{
    BandRules, BandSettings, DownReason, FromProvisioning, LinkProfile, MissingItem, Plan, PlanMesh,
};
use crate::tx_power::Antenna;

/// What a provisioned node has: everything it needs before a band may transmit (ADR-076, ADR-079),
/// with `M`, what its plans have of the mesh ([`FromProvisioning`]). A clone shares the passphrase
/// ([`MeshCredentials`](super::verdict::MeshCredentials)).
#[derive(Debug, Clone)]
pub(super) struct Provisioned<M> {
    pub(super) node_id: NodeId,
    pub(super) mesh: M,
}

/// The provisioned items, or every one that is missing, in the order of [`MissingItem`].
pub(super) fn provisioning<M: FromProvisioning>(
    node_id: Option<NodeId>,
    mesh_name: Option<&MeshName>,
    passphrase: Result<M::Secret, PassphraseProblem>,
) -> Result<Provisioned<M>, NonEmpty<MissingItem>> {
    let node_id = node_id.ok_or(NonEmpty::new(MissingItem::NodeId));
    let mesh_name = mesh_name.ok_or(NonEmpty::new(MissingItem::MeshName));
    let passphrase = passphrase.map_err(|problem| NonEmpty::new(MissingItem::Passphrase(problem)));
    let ((node_id, name), passphrase) = both(both(node_id, mesh_name), passphrase)?;
    Ok(Provisioned {
        node_id,
        mesh: M::from_provisioning(name.mesh_id(), passphrase),
    })
}

/// What the validator alone knows of a band's rules: where the profile keeps them, and the band's
/// mounting check, the only way to the proof its plan holds. Private to `config`, so
/// [`BandRules`], which every crate sees, is no way to a [`Ground`](mounting::Ground).
pub(super) trait CheckedBand: BandRules {
    /// The band's rules in `profile`.
    fn of(profile: &Profile) -> &Self;

    /// The band's mounting check (A1, A4) of the node's `mounting`.
    fn mounting(
        mounting: Option<Mounting>,
        profile: &Profile,
    ) -> Result<Self::Mounting, DownReason>;
}

impl CheckedBand for Mesh24Band {
    fn of(profile: &Profile) -> &Self {
        profile.mesh24()
    }

    fn mounting(mounting: Option<Mounting>, profile: &Profile) -> Result<(), DownReason> {
        mounting::mesh24(mounting, profile)
    }
}

impl CheckedBand for Mesh5Band {
    fn of(profile: &Profile) -> &Self {
        profile.mesh5()
    }

    fn mounting(
        mounting: Option<Mounting>,
        profile: &Profile,
    ) -> Result<mounting::Ground, DownReason> {
        mounting::mesh5(mounting, profile)
    }
}

/// The plan of the band `R`, from its own settings in `bands`, or why it stays down: reasons in
/// the precedence of [`DownReason`].
pub(super) fn plan<R: CheckedBand, M: PlanMesh>(
    bands: &PerBand<RadioSettings>,
    provisioning: &Result<Provisioned<M>, NonEmpty<MissingItem>>,
    node: &NodeSettings,
    profile: &Profile,
    link: &LinkProfile,
) -> Result<Plan<R, M>, DownReason> {
    let input = &bands[R::BAND];
    match input.switch() {
        BandSwitch::Enabled => {}
        BandSwitch::Disabled => return Err(DownReason::DisabledInImage),
    }
    let provisioned = provisioning
        .as_ref()
        .map_err(|missing| DownReason::NotProvisioned(missing.clone()))?;
    match (profile.callsign_id(), node.callsign()) {
        (CallsignId::Required, None) => return Err(DownReason::CallsignRequired),
        (CallsignId::Required, Some(_)) | (CallsignId::NotRequired, _) => {}
    }
    let mounting = R::mounting(node.mounting(), profile)?;
    let antenna =
        Antenna::new(input.antenna_gain(), input.feed_loss()).map_err(DownReason::Antenna)?;
    let settings = BandSettings {
        antenna,
        tx_request: input.tx_request(),
    };
    Plan::new(
        provisioned.clone(),
        link.clone(),
        R::of(profile).clone(),
        mounting,
        settings,
    )
    .map_err(DownReason::TxPowerBelowMinimum)
}
