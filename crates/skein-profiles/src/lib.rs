// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Regulatory profiles (05, ADR-076).
//!
//! The regulatory checks on profile data run once, at build time, in Nix (05 §4,
//! `nix/lib/regulatory.nix`): every shipped profile is checked before `/etc/skein/profiles.json`
//! exists. The runtime trusts that data and only parses it strictly ([`ShippedProfiles::from_json`])
//! into typed values. Runtime checks cover what Nix cannot see: node settings, the loaded regdb and
//! driver read-back (S1.04b, S3.05).
//!
//! It depends on skein-common's shared types alone (ADR-190 item 3). Other crates' tests take its
//! fixtures from `fixtures` and power limits no shipped profile has from `testing` (feature
//! `test-util`, ADR-200).

pub use skein_common::name::UnknownName;

#[cfg(any(test, feature = "test-util"))]
pub mod fixtures;
mod profile;

pub use profile::{
    AllowedPairs, BandLimits, BatmanTimers, CallsignId, ChannelSelection, Dfs, EncryptedTraffic,
    Gateway, LinkSecurity, LinkSettings, Mesh5Band, Mesh24Band, Mountings, PROFILES_PATH,
    PowerLimits, Profile, ProfileError, ProfileFileError, Regdb, RssiThreshold, ShippedProfiles,
};
#[cfg(any(test, feature = "test-util"))]
pub mod testing;
#[cfg(test)]
mod tests;
