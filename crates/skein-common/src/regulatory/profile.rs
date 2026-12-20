// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `/etc/skein/profiles.json`, written by Nix from the build-checked profile data (ADR-076).
//!
//! The regulatory checks run once, at build time, in Nix (05 §4). This module parses the file
//! strictly into typed values and applies no regulatory policy: it rejects malformed structure
//! (unknown or missing keys, values outside their type, pairs that are not 40 MHz pairs), never
//! "too much power" or "wrong band". Raw serde types stay private; callers only see typed values.

use std::fmt;
use std::num::{NonZeroU64, NonZeroUsize};
use std::str::FromStr;
use std::time::Duration;

use serde::{Deserialize, Deserializer};
use thiserror::Error;

use super::freq::{Channel24, FreqRange, Pair40};
use super::{Band, Mounting};
use crate::name::{UnknownName, parse_name};
use crate::non_empty::NonEmpty;
use crate::tx_power::PowerLimits;
use crate::units::{Dbm, TimeUnits};

/// The profile names the plan defines (05 §3, §6). v1 ships `etsi` only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub enum ProfileName {
    /// EU, Italy as reference (05 §3).
    Etsi,
    /// United States, unlicensed (L5, 05 §6.1).
    Fcc,
    /// United States, amateur (L5, 05 §6.2).
    HamUs,
}

impl ProfileName {
    /// Every profile name; with [`Self::as_str`] the only list of names (parsing and printing).
    pub const ALL: [Self; 3] = [Self::Etsi, Self::Fcc, Self::HamUs];

    /// The name as written in Nix and in `node.toml`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Etsi => "etsi",
            Self::Fcc => "fcc",
            Self::HamUs => "ham-us",
        }
    }
}

impl fmt::Display for ProfileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ProfileName {
    type Err = UnknownName;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_name("profile", &Self::ALL, Self::as_str, s)
    }
}

impl TryFrom<String> for ProfileName {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// An ISO 3166 alpha-2 regdomain for cfg80211: exactly two uppercase ASCII letters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Regdomain([u8; 2]);

impl Regdomain {
    /// The two-letter code.
    #[must_use]
    pub fn as_str(&self) -> &str {
        // Only built from two ASCII uppercase letters, so the fallback is never taken.
        std::str::from_utf8(&self.0).unwrap_or("??")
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

/// Regulatory database variant (05 §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub enum Regdb {
    /// Stock upstream wireless-regdb (v1).
    Upstream,
    /// Custom signed database for `ham-us` (L5).
    SkeinHam,
}

impl Regdb {
    /// Every variant; with [`Self::as_str`] the only list of names (parsing and printing).
    pub const ALL: [Self; 2] = [Self::Upstream, Self::SkeinHam];

    /// The name as written in the profile data.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Upstream => "upstream",
            Self::SkeinHam => "skein-ham",
        }
    }
}

impl fmt::Display for Regdb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Regdb {
    type Err = UnknownName;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_name("regdb", &Self::ALL, Self::as_str, s)
    }
}

impl TryFrom<String> for Regdb {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// How the operating `mesh5` pair is chosen (05 §3.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub enum ChannelSelection {
    /// `chan-seq-v1`: order of the allowed pairs from a hash of the mesh ID (ADR-060).
    MeshIdHash,
}

impl ChannelSelection {
    /// Every variant; with [`Self::as_str`] the only list of names (parsing and printing).
    pub const ALL: [Self; 1] = [Self::MeshIdHash];

    /// The name as written in the profile data.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MeshIdHash => "hash(meshId)",
        }
    }
}

impl fmt::Display for ChannelSelection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ChannelSelection {
    type Err = UnknownName;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_name("channel selection", &Self::ALL, Self::as_str, s)
    }
}

impl TryFrom<String> for ChannelSelection {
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

/// Whether a band waits for radar detection before transmitting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Dfs {
    /// No DFS.
    Off,
    /// DFS with a channel availability check of `cac` before transmitting.
    On {
        /// Channel availability check duration.
        cac: Duration,
    },
}

impl Dfs {
    /// From the profile fields `dfs` and `cacS`; `cacS` has no meaning without DFS.
    const fn from_fields(dfs: bool, cac_s: u64) -> Self {
        if dfs {
            Self::On {
                cac: Duration::from_secs(cac_s),
            }
        } else {
            Self::Off
        }
    }
}

/// A malformed profile value that serde alone cannot reject.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProfileError {
    /// The channel width is not 40 MHz.
    #[error("width must be 40 MHz, got {0}")]
    Width(u64),
    /// `allowedPairs` is empty.
    #[error("allowedPairs is empty")]
    NoPairs,
    /// A pair appears twice in `allowedPairs`.
    #[error("allowedPairs contains {0} twice")]
    DuplicatePair(Pair40),
}

/// A required field whose value may be `null` (Nix `nullOr` without a default): unlike a plain
/// `Option`, a missing key is an error.
fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// Accepts only a width of 40 MHz (the profile types allow nothing else).
fn width_40<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    match u64::deserialize(deserializer)? {
        40 => Ok(()),
        other => Err(serde::de::Error::custom(ProfileError::Width(other))),
    }
}

/// One value per mesh band.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerBand<T> {
    mesh24: T,
    mesh5: T,
}

impl<T> PerBand<T> {
    /// The value for `band`.
    #[must_use]
    pub const fn get(&self, band: Band) -> &T {
        match band {
            Band::Mesh24 => &self.mesh24,
            Band::Mesh5 => &self.mesh5,
        }
    }

    fn map<U>(self, f: impl Fn(T) -> U) -> PerBand<U> {
        PerBand {
            mesh24: f(self.mesh24),
            mesh5: f(self.mesh5),
        }
    }
}

/// Bands allowed per mounting class (ADR-058).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mountings {
    ground: PerBand<bool>,
    uas: PerBand<bool>,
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

/// `mesh24`: one fixed HE40 channel pair (05 §2.1).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "RawMesh24")]
pub struct Mesh24Band {
    channel: Channel24,
    max_eirp: Option<Dbm>,
    max_conducted: Option<Dbm>,
    dfs: Dfs,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawMesh24 {
    channel: Channel24,
    #[serde(rename = "widthMHz", deserialize_with = "width_40")]
    width: (),
    #[serde(deserialize_with = "nullable")]
    max_eirp_dbm: Option<Dbm>,
    #[serde(default)]
    max_conducted_dbm: Option<Dbm>,
    dfs: bool,
    cac_s: u64,
}

impl From<RawMesh24> for Mesh24Band {
    fn from(raw: RawMesh24) -> Self {
        let RawMesh24 {
            channel,
            width: (),
            max_eirp_dbm,
            max_conducted_dbm,
            dfs,
            cac_s,
        } = raw;
        Self {
            channel,
            max_eirp: max_eirp_dbm,
            max_conducted: max_conducted_dbm,
            dfs: Dfs::from_fields(dfs, cac_s),
        }
    }
}

impl Mesh24Band {
    /// Primary 20 MHz channel; the HE40 pair is this channel and the one 4 above.
    #[must_use]
    pub const fn channel(&self) -> Channel24 {
        self.channel
    }

    /// The HE40 block.
    #[must_use]
    pub fn block(&self) -> FreqRange {
        self.channel.he40_block()
    }

    /// Maximum EIRP (`None`: no EIRP rule, L5 only).
    #[must_use]
    pub const fn max_eirp(&self) -> Option<Dbm> {
        self.max_eirp
    }

    /// Conducted power cap at the card port, if any.
    #[must_use]
    pub const fn max_conducted(&self) -> Option<Dbm> {
        self.max_conducted
    }

    /// The limits of the TX power formula (05 §2.3).
    #[must_use]
    pub const fn power_limits(&self) -> PowerLimits {
        PowerLimits::new(self.max_eirp, self.max_conducted)
    }

    /// DFS behaviour.
    #[must_use]
    pub const fn dfs(&self) -> Dfs {
        self.dfs
    }
}

/// The allowed `mesh5` pairs: never empty, no duplicates, in canonical order (ascending primary
/// channel, ADR-078), whatever order the profile data lists them in. This is the input of
/// `chan-seq-v1`, so the order is part of the type rather than a convention.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Vec<Pair40>")]
pub struct AllowedPairs(NonEmpty<Pair40>);

impl TryFrom<Vec<Pair40>> for AllowedPairs {
    type Error = ProfileError;

    fn try_from(mut pairs: Vec<Pair40>) -> Result<Self, Self::Error> {
        // Pair40 orders by primary channel, the canonical order.
        pairs.sort_unstable();
        if let Some(dup) = pairs
            .windows(2)
            .find_map(|w| (w[0] == w[1]).then_some(w[0]))
        {
            return Err(ProfileError::DuplicatePair(dup));
        }
        NonEmpty::from_vec(pairs)
            .map(Self)
            .ok_or(ProfileError::NoPairs)
    }
}

impl AllowedPairs {
    /// The lowest pair.
    #[must_use]
    pub const fn first(&self) -> Pair40 {
        *self.0.first()
    }

    /// The number of pairs.
    #[must_use]
    pub const fn count(&self) -> NonZeroUsize {
        self.0.count()
    }

    /// The pairs in canonical order.
    pub fn iter(&self) -> impl Iterator<Item = Pair40> + '_ {
        self.0.iter().copied()
    }

    /// The pairs in canonical order, as a list to reorder (`chan-seq`).
    pub(crate) fn to_non_empty(&self) -> NonEmpty<Pair40> {
        self.0.clone()
    }
}

/// `mesh5`: allowed pairs and how the operating one is chosen (05 §2.1).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "RawMesh5")]
pub struct Mesh5Band {
    pairs: AllowedPairs,
    selection: ChannelSelection,
    max_eirp: Option<Dbm>,
    max_conducted: Option<Dbm>,
    dfs: Dfs,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawMesh5 {
    allowed_pairs: AllowedPairs,
    channel_selection: ChannelSelection,
    #[serde(rename = "widthMHz", deserialize_with = "width_40")]
    width: (),
    #[serde(deserialize_with = "nullable")]
    max_eirp_dbm: Option<Dbm>,
    #[serde(default)]
    max_conducted_dbm: Option<Dbm>,
    dfs: bool,
    cac_s: u64,
}

impl From<RawMesh5> for Mesh5Band {
    fn from(raw: RawMesh5) -> Self {
        let RawMesh5 {
            allowed_pairs,
            channel_selection,
            width: (),
            max_eirp_dbm,
            max_conducted_dbm,
            dfs,
            cac_s,
        } = raw;
        Self {
            pairs: allowed_pairs,
            selection: channel_selection,
            max_eirp: max_eirp_dbm,
            max_conducted: max_conducted_dbm,
            dfs: Dfs::from_fields(dfs, cac_s),
        }
    }
}

impl Mesh5Band {
    /// The allowed pairs.
    #[must_use]
    pub const fn pairs(&self) -> &AllowedPairs {
        &self.pairs
    }

    /// How the operating pair is chosen.
    #[must_use]
    pub const fn selection(&self) -> ChannelSelection {
        self.selection
    }

    /// Maximum EIRP (`None`: no EIRP rule, L5 only).
    #[must_use]
    pub const fn max_eirp(&self) -> Option<Dbm> {
        self.max_eirp
    }

    /// Conducted power cap at the card port, if any.
    #[must_use]
    pub const fn max_conducted(&self) -> Option<Dbm> {
        self.max_conducted
    }

    /// The limits of the TX power formula (05 §2.3).
    #[must_use]
    pub const fn power_limits(&self) -> PowerLimits {
        PowerLimits::new(self.max_eirp, self.max_conducted)
    }

    /// DFS behaviour.
    #[must_use]
    pub const fn dfs(&self) -> Dfs {
        self.dfs
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBands {
    mesh24: Mesh24Band,
    mesh5: Mesh5Band,
}

/// 802.11s link settings that are profile data (05 §2.1, ADR-040).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "RawMeshLink")]
pub struct LinkSettings {
    beacon_interval: TimeUnits,
    basic_rates_mbps: Vec<NonZeroU64>,
    mcast_rate_mbps: NonZeroU64,
    rssi_threshold: PerBand<Dbm>,
    distance_m: PerBand<NonZeroU64>,
    max_peer_links: NonZeroU64,
    plink_timeouts: NonZeroU64,
    max_inactivity: Duration,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawMeshLink {
    #[serde(rename = "beaconIntTU")]
    beacon_int_tu: TimeUnits,
    basic_rates_mbps: Vec<NonZeroU64>,
    mcast_rate_mbps: NonZeroU64,
    rssi_threshold_dbm: PerBand<Dbm>,
    distance_m: PerBand<NonZeroU64>,
    max_peer_links: NonZeroU64,
    plink_timeouts: NonZeroU64,
    max_inactivity_s: NonZeroU64,
}

impl From<RawMeshLink> for LinkSettings {
    fn from(raw: RawMeshLink) -> Self {
        Self {
            beacon_interval: raw.beacon_int_tu,
            basic_rates_mbps: raw.basic_rates_mbps,
            mcast_rate_mbps: raw.mcast_rate_mbps,
            rssi_threshold: raw.rssi_threshold_dbm,
            distance_m: raw.distance_m,
            max_peer_links: raw.max_peer_links,
            plink_timeouts: raw.plink_timeouts,
            max_inactivity: Duration::from_secs(raw.max_inactivity_s.get()),
        }
    }
}

impl LinkSettings {
    /// Beacon interval.
    #[must_use]
    pub const fn beacon_interval(&self) -> TimeUnits {
        self.beacon_interval
    }

    /// Basic rates in Mb/s (802.11b rates disabled).
    #[must_use]
    pub fn basic_rates_mbps(&self) -> &[NonZeroU64] {
        &self.basic_rates_mbps
    }

    /// Multicast rate in Mb/s.
    #[must_use]
    pub const fn mcast_rate_mbps(&self) -> NonZeroU64 {
        self.mcast_rate_mbps
    }

    /// Peering RSSI threshold of `band`.
    #[must_use]
    pub const fn rssi_threshold(&self, band: Band) -> Dbm {
        *self.rssi_threshold.get(band)
    }

    /// Coverage-class distance in metres of `band`; the card uses the larger of the two (ADR-063).
    #[must_use]
    pub const fn distance_m(&self, band: Band) -> NonZeroU64 {
        *self.distance_m.get(band)
    }

    /// Maximum mesh peer links.
    #[must_use]
    pub const fn max_peer_links(&self) -> NonZeroU64 {
        self.max_peer_links
    }

    /// Value of the peering retry, confirm and holding timeouts (05 §2.1).
    #[must_use]
    pub const fn plink_timeouts(&self) -> NonZeroU64 {
        self.plink_timeouts
    }

    /// Mesh peer inactivity timeout.
    #[must_use]
    pub const fn max_inactivity(&self) -> Duration {
        self.max_inactivity
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct RawBatman {
    orig_interval_ms: NonZeroU64,
    elp_interval_ms: PerBand<NonZeroU64>,
}

/// batman-adv timers (05 §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatmanTimers {
    orig_interval: Duration,
    elp_interval: PerBand<Duration>,
}

impl From<RawBatman> for BatmanTimers {
    fn from(raw: RawBatman) -> Self {
        let ms = |v: NonZeroU64| Duration::from_millis(v.get());
        Self {
            orig_interval: ms(raw.orig_interval_ms),
            elp_interval: raw.elp_interval_ms.map(ms),
        }
    }
}

impl BatmanTimers {
    /// OGM interval.
    #[must_use]
    pub const fn orig_interval(&self) -> Duration {
        self.orig_interval
    }

    /// ELP interval of `band`.
    #[must_use]
    pub const fn elp_interval(&self, band: Band) -> Duration {
        *self.elp_interval.get(band)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the profile JSON written by Nix (05 §2.1); Profile turns each flag into an enum"
)]
struct RawProfile {
    regdomain: Regdomain,
    regdb: Regdb,
    crypto: bool,
    callsign_id: bool,
    ham_traffic_warning: bool,
    gateway_allowed: bool,
    mountings: Mountings,
    bands: RawBands,
    mesh: LinkSettings,
    batman: RawBatman,
    gossip_interval_s: NonZeroU64,
}

/// One regulatory profile as shipped in the image, checked by Nix at build time (05 §4).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "RawProfile")]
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
            mountings: raw.mountings,
            mesh24: raw.bands.mesh24,
            mesh5: raw.bands.mesh5,
            link: raw.mesh,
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
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShippedProfiles {
    etsi: Profile,
}

impl ShippedProfiles {
    /// Parses `/etc/skein/profiles.json`.
    ///
    /// # Errors
    /// [`ProfileFileError`] if the file does not have the shape Nix writes (unknown or missing
    /// keys, wrong types, values outside their type).
    pub fn from_json(json: &str) -> Result<Self, ProfileFileError> {
        Ok(serde_json::from_str(json)?)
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
