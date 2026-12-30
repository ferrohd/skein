// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `/etc/skein/profiles.json`, written by Nix from the build-checked profile data (ADR-076).
//!
//! The regulatory checks run once, at build time, in Nix (05 §4). This module parses the file
//! strictly into typed values and applies no regulatory policy: it rejects malformed structure
//! (unknown or missing keys, values outside their type, pairs that are not 40 MHz pairs), never
//! "too much power" or "wrong band". Raw serde types stay private; callers only see typed values.

use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

mod band;
mod link;
mod raw;

pub use band::{
    AllowedPairs, BandLimits, ChannelSelection, Dfs, Mesh5Band, Mesh24Band, PowerLimits,
    ProfileError,
};
#[cfg(test)]
pub(crate) use band::{MaxConducted, MaxEirp};
pub use link::{BatmanTimers, LinkSettings, RssiThreshold};

use raw::{RawMountings, RawProfile, RawShippedProfiles};

use crate::name::{TextForm, UnknownName};
use crate::radio::{Band, Mounting, PerBand};

/// The profile names the plan defines (05 §3, §6). v1 ships `etsi` only. The text form is the name
/// in Nix and in `node.toml`.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub enum ProfileName {
    /// EU, Italy as reference (05 §3).
    #[strum(to_string = "etsi")]
    Etsi,
    /// United States, unlicensed (L5, 05 §6.1).
    #[strum(to_string = "fcc")]
    Fcc,
    /// United States, amateur (L5, 05 §6.2).
    #[strum(to_string = "ham-us")]
    HamUs,
}

impl TextForm for ProfileName {
    const WHAT: &'static str = "profile";
}

impl TryFrom<String> for ProfileName {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// An ISO 3166 alpha-2 regdomain for cfg80211: exactly two uppercase ASCII letters, which its only
/// constructor, `TryFrom<String>`, checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Regdomain([u8; 2]);

impl Regdomain {
    /// The two-letter code.
    ///
    /// # Panics
    /// Never: the two letters are ASCII, which is UTF-8.
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "an invariant: the only constructor keeps two ASCII uppercase letters, which are \
                  UTF-8; a code written into cfg80211 is never replaced by a made-up one"
    )]
    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("two ASCII uppercase letters are UTF-8")
    }
}

/// A regdomain that is not two uppercase ASCII letters.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("regdomain must be two uppercase letters, got {0:?}")]
pub struct RegdomainError(String);

impl TryFrom<String> for Regdomain {
    type Error = RegdomainError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        match s.as_bytes() {
            &[a, b] if a.is_ascii_uppercase() && b.is_ascii_uppercase() => Ok(Self([a, b])),
            _ => Err(RegdomainError(s)),
        }
    }
}

impl fmt::Display for Regdomain {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Regulatory database variant (05 §5.1). The text form is the name in the profile data.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub enum Regdb {
    /// Stock upstream wireless-regdb (v1).
    #[strum(to_string = "upstream")]
    Upstream,
    /// Custom signed database for `ham-us` (L5).
    #[strum(to_string = "skein-ham")]
    SkeinHam,
}

impl TextForm for Regdb {
    const WHAT: &'static str = "regdb";
}

impl TryFrom<String> for Regdb {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// Link-layer security of both mesh interfaces (05 §2.1 `crypto`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkSecurity {
    /// SAE with CCMP-128 and PMF required (`ieee80211w=2`).
    Sae,
    /// No encryption (ham profiles only, L5).
    Open,
}

/// Clear-text callsign identification (05 §2.1 `callsignId`; ham profiles only, L5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CallsignId {
    /// No identification needed.
    NotRequired,
    /// The node must identify with its callsign (A14: a callsign must be configured).
    Required,
}

/// Reaction to encrypted user traffic (05 §2.1 `hamTrafficWarning`; ham profiles only, L5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EncryptedTraffic {
    /// Nothing to report.
    Silent,
    /// Warn, never block.
    Warn,
}

/// Whether an Ethernet uplink / batman gateway is permitted (05 §2.1 `gatewayAllowed`, ADR-043).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gateway {
    /// A node may act as gateway.
    Allowed,
    /// No gateway under this profile.
    Forbidden,
}

/// Bands allowed per mounting class (ADR-055).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mountings {
    ground: PerBand<bool>,
    uas: PerBand<bool>,
}

impl From<RawMountings> for Mountings {
    fn from(raw: RawMountings) -> Self {
        let RawMountings { ground, uas } = raw;
        Self { ground, uas }
    }
}

impl Mountings {
    /// Whether `mounting` may use `band`.
    #[must_use]
    pub const fn allows(&self, mounting: Mounting, band: Band) -> bool {
        let bands = match mounting {
            Mounting::Ground => &self.ground,
            Mounting::Uas => &self.uas,
        };
        *bands.get(band)
    }
}

/// One regulatory profile as shipped in the image, checked by Nix at build time (05 §4).
///
/// The runtime trusts it because Nix checked it (ADR-076), so it comes only from the file Nix
/// writes, through [`ShippedProfiles::from_json`]; deserializing one directly does not compile:
///
/// ```compile_fail,E0277
/// use skein_common::regulatory::Profile;
/// let profile: Profile = serde_json::from_str("{}").expect("JSON");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    regdomain: Regdomain,
    regdb: Regdb,
    security: LinkSecurity,
    callsign_id: CallsignId,
    encrypted_traffic: EncryptedTraffic,
    gateway: Gateway,
    mountings: Mountings,
    mesh24: Mesh24Band,
    mesh5: Mesh5Band,
    link: LinkSettings,
    batman: BatmanTimers,
    gossip_interval: Duration,
}

impl From<RawProfile> for Profile {
    fn from(raw: RawProfile) -> Self {
        Self {
            regdomain: raw.regdomain,
            regdb: raw.regdb,
            security: if raw.crypto {
                LinkSecurity::Sae
            } else {
                LinkSecurity::Open
            },
            callsign_id: if raw.callsign_id {
                CallsignId::Required
            } else {
                CallsignId::NotRequired
            },
            encrypted_traffic: if raw.ham_traffic_warning {
                EncryptedTraffic::Warn
            } else {
                EncryptedTraffic::Silent
            },
            gateway: if raw.gateway_allowed {
                Gateway::Allowed
            } else {
                Gateway::Forbidden
            },
            mountings: raw.mountings.into(),
            mesh24: raw.bands.mesh24.into(),
            mesh5: raw.bands.mesh5.into(),
            link: raw.mesh.into(),
            batman: raw.batman.into(),
            gossip_interval: Duration::from_secs(raw.gossip_interval_s.get()),
        }
    }
}

impl Profile {
    /// Regdomain to set in cfg80211.
    #[must_use]
    pub const fn regdomain(&self) -> Regdomain {
        self.regdomain
    }

    /// Regulatory database variant.
    #[must_use]
    pub const fn regdb(&self) -> Regdb {
        self.regdb
    }

    /// Link-layer security of both mesh interfaces.
    #[must_use]
    pub const fn security(&self) -> LinkSecurity {
        self.security
    }

    /// Whether the node must identify with its callsign (ham profiles, L5; A14).
    #[must_use]
    pub const fn callsign_id(&self) -> CallsignId {
        self.callsign_id
    }

    /// Reaction to encrypted user traffic (ham profiles, L5).
    #[must_use]
    pub const fn encrypted_traffic(&self) -> EncryptedTraffic {
        self.encrypted_traffic
    }

    /// Whether a gateway uplink is permitted.
    #[must_use]
    pub const fn gateway(&self) -> Gateway {
        self.gateway
    }

    /// Bands allowed per mounting class.
    #[must_use]
    pub const fn mountings(&self) -> &Mountings {
        &self.mountings
    }

    /// `mesh24` data.
    #[must_use]
    pub const fn mesh24(&self) -> &Mesh24Band {
        &self.mesh24
    }

    /// `mesh5` data.
    #[must_use]
    pub const fn mesh5(&self) -> &Mesh5Band {
        &self.mesh5
    }

    /// 802.11s link settings.
    #[must_use]
    pub const fn link(&self) -> &LinkSettings {
        &self.link
    }

    /// batman-adv timers.
    #[must_use]
    pub const fn batman(&self) -> &BatmanTimers {
        &self.batman
    }

    /// Gossip announce interval.
    #[must_use]
    pub const fn gossip_interval(&self) -> Duration {
        self.gossip_interval
    }
}

/// `/etc/skein/profiles.json` is not valid profile data.
#[derive(Debug, Error)]
#[error("invalid profile data")]
pub struct ProfileFileError(#[from] serde_json::Error);

impl ProfileFileError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self.0.classify() {
            serde_json::error::Category::Io => "profile-file-io",
            serde_json::error::Category::Syntax => "profile-file-syntax",
            serde_json::error::Category::Data => "profile-file-data",
            serde_json::error::Category::Eof => "profile-file-eof",
        }
    }
}

/// The profiles shipped in the image: a closed set, `etsi` in v1 (05 §6 adds `fcc` and `ham-us`).
///
/// [`Self::from_json`] is the only way to them; deserializing them directly does not compile:
///
/// ```compile_fail,E0277
/// use skein_common::regulatory::ShippedProfiles;
/// let shipped: ShippedProfiles = serde_json::from_str("{}").expect("JSON");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShippedProfiles {
    etsi: Profile,
}

impl From<RawShippedProfiles> for ShippedProfiles {
    fn from(raw: RawShippedProfiles) -> Self {
        Self {
            etsi: raw.etsi.into(),
        }
    }
}

impl ShippedProfiles {
    /// Parses `/etc/skein/profiles.json`.
    ///
    /// # Errors
    /// [`ProfileFileError`] if the file does not have the shape Nix writes (unknown or missing
    /// keys, wrong types, values outside their type).
    pub fn from_json(json: &str) -> Result<Self, ProfileFileError> {
        Ok(serde_json::from_str::<RawShippedProfiles>(json)?.into())
    }

    /// Every shipped profile with its name.
    pub fn iter(&self) -> impl Iterator<Item = (ProfileName, &Profile)> {
        [(ProfileName::Etsi, &self.etsi)].into_iter()
    }

    /// The profile `name`, if it is shipped.
    #[must_use]
    pub const fn get(&self, name: ProfileName) -> Option<&Profile> {
        match name {
            ProfileName::Etsi => Some(&self.etsi),
            ProfileName::Fcc | ProfileName::HamUs => None,
        }
    }
}
