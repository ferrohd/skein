// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The mounting checks of each band (05 §4: A1, A4) and the [`Ground`] proof `mesh5`'s gives. The
//! proof's constructor is private to this module, so [`mesh5`] is the only way to one.

use skein_common::radio::{Band, Mounting};
use skein_profiles::{BandUse, Profile};

use super::verdict::DownReason;

/// Proof that a node's mounting is `ground`, the only one on which `mesh5` may run (05 §3.2, A4).
/// Only the validator makes one, from the node's configured mounting, and
/// [`Mesh5Plan`](super::Mesh5Plan) holds it.
///
/// Its constructor and its field are private, so no code outside the crate makes one, and
/// [`BandRules`](super::BandRules), whose `mesh5` names it, gives none:
///
/// ```compile_fail,E0624,E0423
/// use skein_config::Ground;
/// let ground = Ground::new();
/// let ground = Ground(());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ground(());

impl Ground {
    /// The proof, for [`mesh5`] alone.
    const fn new() -> Self {
        Self(())
    }

    /// The mounting it proves.
    #[must_use]
    pub const fn mounting(self) -> Mounting {
        Mounting::Ground
    }
}

/// A4 for `mesh24`: without a mounting it runs (05 §5.4); with one, the profile's table decides.
pub(super) const fn mesh24(
    mounting: Option<Mounting>,
    profile: &Profile,
) -> Result<(), DownReason> {
    let Some(mounting) = mounting else {
        return Ok(());
    };
    match profile.mountings().band_use(mounting, Band::Mesh24) {
        BandUse::Allowed => Ok(()),
        BandUse::Forbidden => Err(DownReason::MountingForbids(mounting)),
    }
}

/// A1 and A4 for `mesh5`: it runs on a `ground` node only (05 §5 step 3), and only if the profile's
/// table allows it there. The [`Ground`] it gives is the only way to one.
pub(super) const fn mesh5(
    mounting: Option<Mounting>,
    profile: &Profile,
) -> Result<Ground, DownReason> {
    match mounting {
        None => Err(DownReason::MountingUnset),
        // 5470–5725 MHz: "use for UAS ... not permitted" (05 §3.2), whatever a profile's table says.
        Some(Mounting::Uas) => Err(DownReason::MountingForbids(Mounting::Uas)),
        Some(Mounting::Ground) => {
            let band_use = profile.mountings().band_use(Mounting::Ground, Band::Mesh5);
            match band_use {
                BandUse::Allowed => Ok(Ground::new()),
                BandUse::Forbidden => Err(DownReason::MountingForbids(Mounting::Ground)),
            }
        }
    }
}
