// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Regulatory profiles (05, ADR-076).
//!
//! The regulatory checks on profile data run once, at build time, in Nix (05 §4,
//! `nix/lib/regulatory.nix`): every shipped profile is checked before `/etc/skein/profiles.json`
//! exists. The runtime trusts that data and only parses it strictly ([`ShippedProfiles::from_json`])
//! into typed values. Runtime checks cover what Nix cannot see: node settings, the loaded regdb and
//! driver read-back (S1.04b, S3.05).

use serde::Deserialize;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use crate::name::TextForm;
pub use crate::name::UnknownName;

mod freq;
mod profile;

pub use freq::{Channel5, Channel24, ChannelError, FreqRange, Khz, Pair40, PairError};
pub use profile::{
    AllowedPairs, BatmanTimers, CallsignId, ChannelSelection, Dfs, EncryptedTraffic, Gateway,
    LinkSecurity, LinkSettings, Mesh5Band, Mesh24Band, Mountings, PerBand, Profile, ProfileError,
    ProfileFileError, ProfileName, Regdb, Regdomain, RegdomainError, ShippedProfiles,
};

/// A mesh band of the Wi-Fi card. The text form is the interface name, also the key in `node.toml`
/// (`[radio.mesh24]`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum Band {
    /// 2.4 GHz, `mesh24`.
    #[strum(to_string = "mesh24")]
    Mesh24,
    /// 5 GHz, `mesh5`.
    #[strum(to_string = "mesh5")]
    Mesh5,
}

impl TextForm for Band {
    const WHAT: &'static str = "band";
}

/// Mounting class of a node (ADR-058); set by the operator, no default (05 §2.2). The text form is
/// the name in `node.toml`.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Deserialize,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[serde(try_from = "String")]
pub enum Mounting {
    /// Handheld, worn, tripod relay, portable node inside a vehicle.
    #[strum(to_string = "ground")]
    Ground,
    /// Drone-mounted.
    #[strum(to_string = "uas")]
    Uas,
}

impl TextForm for Mounting {
    const WHAT: &'static str = "mounting";
}

impl TryFrom<String> for Mounting {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

#[cfg(test)]
mod tests;
