// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Regulatory profiles (05, ADR-076).
//!
//! The regulatory checks on profile data run once, at build time, in Nix (05 §4,
//! `nix/lib/regulatory.nix`): every shipped profile is checked before `/etc/skein/profiles.json`
//! exists. The runtime trusts that data and only parses it strictly ([`ShippedProfiles::from_json`])
//! into typed values. Runtime checks cover what Nix cannot see: node settings, the loaded regdb and
//! driver read-back (S1.04b, S3.05).

pub use crate::name::UnknownName;

mod profile;

pub use profile::{
    AllowedPairs, BandLimits, BatmanTimers, CallsignId, ChannelSelection, Dfs, EncryptedTraffic,
    Gateway, LinkSecurity, LinkSettings, Mesh5Band, Mesh24Band, Mountings, PowerLimits, Profile,
    ProfileError, ProfileFileError, ProfileName, Regdb, Regdomain, RegdomainError, RssiThreshold,
    ShippedProfiles,
};
#[cfg(test)]
pub(crate) use profile::{MaxConducted, MaxEirp};

#[cfg(test)]
mod tests;
