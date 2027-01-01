// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `/etc/skein/profiles.json`, written by Nix from the build-checked profile data (ADR-076).
//!
//! The regulatory checks run once, at build time, in Nix (05 §4). This module parses the file
//! strictly into typed values and applies no regulatory policy: it rejects malformed structure
//! (unknown or missing keys, values outside their type, pairs that are not 40 MHz pairs), never
//! "too much power" or "wrong band". Raw serde types stay private; callers only see typed values.

use std::time::Duration;

use serde::Deserialize;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

mod band;
mod link;
mod raw;
#[cfg(any(test, feature = "test-util"))]
pub(super) mod testing;

pub use band::{
    AllowedPairs, BandLimits, ChannelSelection, Dfs, Mesh5Band, Mesh24Band, PowerLimits,
    ProfileError,
};
pub use link::{BatmanTimers, LinkSettings, RssiThreshold};

use raw::{RawMountings, RawProfile, RawShippedProfiles};

use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::{Band, Mounting, PerBand, ProfileName, Regdomain};

/// `/etc/skein/profiles.json` (ADR-076).
pub const PROFILES_PATH: &str = "/etc/skein/profiles.json";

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

/// Whether a mounting class may use a band (ADR-055): an entry of a profile's `mountings` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BandUse {
    /// The mounting may use the band.
    Allowed,
    /// The mounting may not use the band.
    Forbidden,
}

impl BandUse {
    /// The profile data's entry: `true` allows the band.
    const fn of_entry(allowed: bool) -> Self {
        if allowed {
            Self::Allowed
        } else {
            Self::Forbidden
        }
    }
}

/// Bands allowed per mounting class (ADR-055).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mountings {
    ground: PerBand<BandUse>,
    uas: PerBand<BandUse>,
}

impl From<RawMountings> for Mountings {
    fn from(raw: RawMountings) -> Self {
        let RawMountings { ground, uas } = raw;
        Self {
            ground: ground.map(BandUse::of_entry),
            uas: uas.map(BandUse::of_entry),
        }
    }
}

impl Mountings {
    /// What the profile's table says of `mounting` on `band` (ADR-055).
    #[must_use]
    pub const fn band_use(&self, mounting: Mounting, band: Band) -> BandUse {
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
/// use skein_profiles::Profile;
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
/// use skein_profiles::ShippedProfiles;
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
