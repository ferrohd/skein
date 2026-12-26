// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The runtime checks of one band (05 §4: A1, A4, A6, A14, A16) and the provisioning every band
//! needs (ADR-076, ADR-079). A6 is [`Antenna::new`], the only way to the antenna data the TX power
//! formula takes. Profile data is not re-checked: Nix checked it at build time (ADR-076).

use super::verdict::{
    BandSettings, DownReason, FromProvisioning, Ground, MissingItem, PassphraseProblem,
};
use super::{BandInput, files};
use crate::identity::{MeshName, NodeId};
use crate::non_empty::{NonEmpty, both};
use crate::regulatory::{Band, CallsignId, Mounting, Profile};
use crate::tx_power::{self, Antenna, TxCeiling};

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

/// What a band passed: everything its plan needs from the checks, and `W`, what the band's
/// mounting check gives.
pub(super) struct Checked<W, M> {
    pub(super) provisioned: Provisioned<M>,
    pub(super) settings: BandSettings,
    pub(super) tx_ceiling: TxCeiling,
    pub(super) mounting: W,
}

/// The verdict for one band, reasons in the precedence of [`DownReason`]; `mounting` is the band's
/// own mounting check (A1, A4).
pub(super) fn band_verdict<W, M: Clone>(
    band: Band,
    input: &BandInput,
    provisioning: &Result<Provisioned<M>, NonEmpty<MissingItem>>,
    node: &files::NodeSection,
    profile: &Profile,
    mounting: impl FnOnce(Option<Mounting>) -> Result<W, DownReason>,
) -> Result<Checked<W, M>, DownReason> {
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
    let antenna = Antenna::new(input.antenna_gain, input.feed_loss).map_err(DownReason::Antenna)?;
    let settings = BandSettings {
        antenna,
        tx_request: input.tx_request,
    };
    let limits = match band {
        Band::Mesh24 => profile.mesh24().limits().power_limits(),
        Band::Mesh5 => profile.mesh5().limits().power_limits(),
    };
    let tx_ceiling = tx_power::ceiling(limits, settings.antenna, settings.tx_request)
        .map_err(DownReason::TxPowerBelowMinimum)?;
    Ok(Checked {
        provisioned: provisioned.clone(),
        settings,
        tx_ceiling,
        mounting,
    })
}

/// A4 for `mesh24`: without a mounting it runs (05 §5.4); with one, the profile's table decides.
pub(super) const fn mesh24_mounting(
    mounting: Option<Mounting>,
    profile: &Profile,
) -> Result<(), DownReason> {
    match mounting {
        None => Ok(()),
        Some(mounting) if profile.mountings().allows(mounting, Band::Mesh24) => Ok(()),
        Some(mounting) => Err(DownReason::MountingForbids(mounting)),
    }
}

/// A1 and A4 for `mesh5`: it runs on a `ground` node only (05 §5 step 3), and only if the profile's
/// table allows it there. The [`Ground`] it gives is the only way to one.
pub(super) const fn mesh5_mounting(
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
