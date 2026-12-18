// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Regulatory profiles (05, ADR-076).
//!
//! The regulatory checks on profile data run once, at build time, in Nix (05 §4,
//! `nix/lib/regulatory.nix`): every shipped profile is checked before `/etc/skein/profiles.json`
//! exists. The runtime trusts that data and only parses it strictly ([`ShippedProfiles::from_json`])
//! into typed values. Runtime checks cover what Nix cannot see: node settings, the loaded regdb and
//! driver read-back (S1.04b, S3.05).

use std::fmt;
use std::str::FromStr;

use serde::Deserialize;

pub use crate::name::UnknownName;
use crate::name::parse_name;

mod freq;
mod profile;

pub use freq::{Channel5, Channel24, ChannelError, FreqRange, Khz, Pair40, PairError};
pub use profile::{
    AllowedPairs, BatmanTimers, CallsignId, ChannelSelection, Dfs, EncryptedTraffic, Gateway,
    LinkSecurity, LinkSettings, Mesh5Band, Mesh24Band, Mountings, PerBand, Profile, ProfileError,
    ProfileFileError, ProfileName, Regdb, Regdomain, RegdomainError, ShippedProfiles,
};

/// A mesh band of the Wi-Fi card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Band {
    /// 2.4 GHz, `mesh24`.
    Mesh24,
    /// 5 GHz, `mesh5`.
    Mesh5,
}

impl Band {
    /// Every band; with [`Self::as_str`] the only list of names (parsing and printing).
    pub const ALL: [Self; 2] = [Self::Mesh24, Self::Mesh5];

    /// The interface name, also used as key in `node.toml` (`[radio.mesh24]`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mesh24 => "mesh24",
            Self::Mesh5 => "mesh5",
        }
    }
}

impl fmt::Display for Band {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Band {
    type Err = UnknownName;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_name("band", &Self::ALL, Self::as_str, s)
    }
}

/// Mounting class of a node (ADR-058); set by the operator, no default (05 §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub enum Mounting {
    /// Handheld, worn, tripod relay, portable node inside a vehicle.
    Ground,
    /// Drone-mounted.
    Uas,
}

impl Mounting {
    /// Every mounting; with [`Self::as_str`] the only list of names (parsing and printing).
    pub const ALL: [Self; 2] = [Self::Ground, Self::Uas];

    /// The name as written in `node.toml`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ground => "ground",
            Self::Uas => "uas",
        }
    }
}

impl fmt::Display for Mounting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Mounting {
    type Err = UnknownName;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_name("mounting", &Self::ALL, Self::as_str, s)
    }
}

impl TryFrom<String> for Mounting {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

#[cfg(test)]
mod tests;
