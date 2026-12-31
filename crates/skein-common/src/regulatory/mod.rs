// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Regulatory profiles (05, ADR-076).
//!
//! The regulatory checks on profile data run once, at build time, in Nix (05 §4,
//! `nix/lib/regulatory.nix`): every shipped profile is checked before `/etc/skein/profiles.json`
//! exists. The runtime trusts that data and only parses it strictly ([`ShippedProfiles::from_json`])
//! into typed values. Runtime checks cover what Nix cannot see: node settings, the loaded regdb and
//! driver read-back (S1.04b, S3.05).

use std::ops::Index;

use serde::Deserialize;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use crate::name::TextForm;
pub use crate::name::UnknownName;

mod freq;
mod profile;

pub use freq::{Channel5, Channel24, ChannelError, FreqRange, Khz, Pair40, PairError};
pub use profile::{
    AllowedPairs, BandLimits, BatmanTimers, CallsignId, ChannelSelection, Dfs, EncryptedTraffic,
    Gateway, LinkSecurity, LinkSettings, Mesh5Band, Mesh24Band, Mountings, PowerLimits, Profile,
    ProfileError, ProfileFileError, ProfileName, Regdb, Regdomain, RegdomainError, RssiThreshold,
    ShippedProfiles,
};
#[cfg(test)]
pub(crate) use profile::{MaxConducted, MaxEirp};

/// A mesh band of the Wi-Fi card. The text form is the interface name, also the key in `node.toml`
/// (`[radio.mesh24]`).
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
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

impl TryFrom<String> for Band {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// One value for each band: every band has one, so a lookup never fails, and a new band fails to
/// compile here alone. In data it is a table with exactly the keys `mesh24` and `mesh5`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerBand<T> {
    mesh24: T,
    mesh5: T,
}

impl<T> PerBand<T> {
    /// The value of each band.
    #[must_use]
    pub const fn new(mesh24: T, mesh5: T) -> Self {
        Self { mesh24, mesh5 }
    }

    /// The value `f` gives each band, in [`Band::VARIANTS`] order.
    pub fn from_fn(mut f: impl FnMut(Band) -> T) -> Self {
        let mesh24 = f(Band::Mesh24);
        let mesh5 = f(Band::Mesh5);
        Self { mesh24, mesh5 }
    }

    /// The value for `band`.
    #[must_use]
    pub const fn get(&self, band: Band) -> &T {
        match band {
            Band::Mesh24 => &self.mesh24,
            Band::Mesh5 => &self.mesh5,
        }
    }

    /// Each band's value through `f`.
    pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> PerBand<U> {
        PerBand {
            mesh24: f(self.mesh24),
            mesh5: f(self.mesh5),
        }
    }

    /// Each band with its value, in [`Band::VARIANTS`] order.
    pub fn iter(&self) -> impl Iterator<Item = (Band, &T)> {
        Band::VARIANTS.iter().map(|&band| (band, self.get(band)))
    }
}

impl<T> Index<Band> for PerBand<T> {
    type Output = T;

    fn index(&self, band: Band) -> &T {
        self.get(band)
    }
}

/// Mounting class of a node (ADR-055); set by the operator, no default (05 §2.2). The text form is
/// the name in `node.toml`.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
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
