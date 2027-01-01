// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The radio vocabulary that pure cores, adapter crates and the simulator share (ADR-178 item 4,
//! ADR-190 item 1): the bands ([`Band`], [`PerBand`]) and the mounting ([`Mounting`]); the
//! profile names and regulatory domains ([`ProfileName`], [`Regdomain`]); the TX power levels
//! mac80211 sets ([`TxLevel`]); the coverage class of a card ([`CoverageClass`]); a network
//! interface's index ([`IfIndex`]); frequencies and channels ([`Khz`], [`FreqRange`], [`Channel24`],
//! [`Channel5`], [`Pair40`]); what the kernel reports of a mesh interface and its peers
//! ([`Width`], [`Signal`], [`PeerLink`], [`Throughput`], [`Bitrate`]); and the multicast groups
//! and ports of 04 §9 ([`groups`]).
//!
//! It builds on no module of skein-common but `name` and `units`: the regulatory profiles, the TX
//! power formula and the node configuration take its types, not it theirs.

use std::fmt;
use std::num::{NonZeroU32, TryFromIntError};
use std::ops::Index;

use serde::Deserialize;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use crate::name::{TextForm, UnknownName};
use crate::units::{Dbm, Metres};

mod freq;
pub mod groups;
mod rate;

pub use freq::{Channel5, Channel24, ChannelError, FreqRange, Khz, Pair40, PairError};
pub use rate::{Bitrate, Mbps, Throughput};

/// Hundredths of a dBm (mBm) per dBm.
const MBM_PER_DBM: u32 = 100;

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

/// A TX power mac80211 can set: a whole, non-negative dBm. `ieee80211_set_tx_power`
/// (net/mac80211/cfg.c) refuses negative and fractional values (ADR-080).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TxLevel(u8);

impl TxLevel {
    /// The level `dbm` dBm.
    #[must_use]
    pub const fn from_dbm(dbm: u8) -> Self {
        Self(dbm)
    }

    /// The highest level at or below `mbm` hundredths of a dBm, e.g. a channel's maximum from
    /// nl80211 (`NL80211_FREQUENCY_ATTR_MAX_TX_POWER`); saturates at 255 dBm.
    #[must_use]
    pub fn from_mbm_floor(mbm: u32) -> Self {
        Self(u8::try_from(mbm / MBM_PER_DBM).unwrap_or(u8::MAX))
    }

    /// The highest level at or below `power`, the whole dBm the TX power formula sets (05 §2.3,
    /// ADR-080); saturates at 255 dBm. `None` below 0 dBm, where there is no level: mac80211
    /// refuses a negative power, and the band stays down (A16).
    #[must_use]
    pub fn floor(power: Dbm) -> Option<Self> {
        u32::try_from(power.hundredths())
            .ok()
            .map(Self::from_mbm_floor)
    }

    /// The level in dBm.
    #[must_use]
    pub const fn dbm(self) -> u8 {
        self.0
    }

    /// The level in mBm, as nl80211 takes it (`NL80211_ATTR_WIPHY_TX_POWER_LEVEL`).
    #[must_use]
    pub fn mbm(self) -> u32 {
        // At most 255 × 100.
        u32::from(self.0).saturating_mul(MBM_PER_DBM)
    }

    /// The level as a power.
    #[must_use]
    pub fn power(self) -> Dbm {
        Dbm::from_whole(i16::from(self.0))
    }
}

impl fmt::Display for TxLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} dBm", self.0)
    }
}

/// The link distance in metres one coverage class covers: 3 µs of air propagation time per class
/// (IEEE 802.11-2007 table 7-27), there and back at 300 m/µs (04 §4.2; iw 6.17 `phy.c:678-685`).
const METRES_PER_COVERAGE_CLASS: u64 = 450;

/// A card's coverage class, which sets its ACK and CCA timeouts for a link distance: 0 to 255, as
/// nl80211 sets and reads it (`NL80211_ATTR_WIPHY_COVERAGE_CLASS`, a `u8`). A card has one, so a
/// node applies the class of the longer of its bands' distances (04 §4.2, ADR-063).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CoverageClass(u8);

impl CoverageClass {
    /// The largest class, the most nl80211's `u8` holds: it covers 114 750 m (04 §4.2, ADR-210).
    pub const LARGEST: Self = Self(u8::MAX);

    /// The class `class`, as nl80211 reads it.
    #[must_use]
    pub const fn new(class: u8) -> Self {
        Self(class)
    }

    /// The class for a link `distance` long, as `iw phy <phy> set distance` computes it (04 §4.2,
    /// ADR-210): the distance over 450 m, rounded up, `(distance + 449) / 450` (iw 6.17
    /// `phy.c:685`).
    ///
    /// A node's class is never refused: past A18's 114 750 m, which no profile the node trusts has
    /// (05 §4, ADR-076), a node takes [`Self::LARGEST`] (owner decision of 2027-01-01, #974; the
    /// profile's `LinkSettings::coverage_class`).
    ///
    /// # Errors
    /// [`DistanceTooLong`] beyond class 255, 114 750 m, which iw refuses too (`phy.c:686-687`).
    pub fn for_distance(distance: Metres) -> Result<Self, DistanceTooLong> {
        let metres = distance.get().get();
        u8::try_from(metres.div_ceil(METRES_PER_COVERAGE_CLASS))
            .ok()
            .map(Self)
            .ok_or(DistanceTooLong(metres))
    }

    /// The class, as nl80211 sets it.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl fmt::Display for CoverageClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A network interface's index (`ifindex`), which the kernel never makes 0: it names the device a
/// reading was of, as a device deleted and made again gets another index, and one moved out of the
/// network namespace is found by it no more (ADR-180 item 9). rtnetlink, nl80211 and batman-adv
/// carry it as a `u32`: a reply's is read with `IfIndex::try_from`, which refuses 0, and a
/// request's written with `u32::from`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IfIndex(NonZeroU32);

/// The interface at the index a netlink reply gives; 0, which names none, is std's
/// [`TryFromIntError`]. Every reader so far takes 0 as no interface. One that must report it wraps
/// this error in its own, which names the attribute and has a kind (ADR-216), as radiod's reading
/// of its `RTM_NEWLINK` reply will (S3.02).
impl TryFrom<u32> for IfIndex {
    type Error = TryFromIntError;

    fn try_from(index: u32) -> Result<Self, TryFromIntError> {
        NonZeroU32::try_from(index).map(Self)
    }
}

/// The index as a netlink request carries it.
impl From<IfIndex> for u32 {
    fn from(index: IfIndex) -> Self {
        index.0.get()
    }
}

impl IfIndex {
    /// The interface with index `index`.
    #[must_use]
    pub const fn new(index: NonZeroU32) -> Self {
        Self(index)
    }

    /// The index.
    #[must_use]
    pub const fn get(self) -> NonZeroU32 {
        self.0
    }
}

impl fmt::Display for IfIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A link distance beyond coverage class 255 (114 750 m), which no card can be set to.
///
/// No kind: it reaches no log or metric, as skein-radio-core's plan takes it as no action
/// (ADR-216 item 1); #867 decides whether that discard stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a distance of {0} m is beyond coverage class 255 (114750 m)")]
pub struct DistanceTooLong(u64);

/// A channel's width: one of nl80211's (`enum nl80211_chan_width`, in its order). The text form is
/// the `width` column's: the MHz, `20-noht` or `80+80` (ADR-111).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum Width {
    /// 20 MHz without HT.
    #[strum(to_string = "20-noht")]
    NoHt20,
    /// 20 MHz.
    #[strum(to_string = "20")]
    Mhz20,
    /// 40 MHz.
    #[strum(to_string = "40")]
    Mhz40,
    /// 80 MHz.
    #[strum(to_string = "80")]
    Mhz80,
    /// 80+80 MHz.
    #[strum(to_string = "80+80")]
    Mhz80Plus80,
    /// 160 MHz.
    #[strum(to_string = "160")]
    Mhz160,
    /// 5 MHz.
    #[strum(to_string = "5")]
    Mhz5,
    /// 10 MHz.
    #[strum(to_string = "10")]
    Mhz10,
    /// 1 MHz (S1G).
    #[strum(to_string = "1")]
    Mhz1,
    /// 2 MHz (S1G).
    #[strum(to_string = "2")]
    Mhz2,
    /// 4 MHz (S1G).
    #[strum(to_string = "4")]
    Mhz4,
    /// 8 MHz (S1G).
    #[strum(to_string = "8")]
    Mhz8,
    /// 16 MHz (S1G).
    #[strum(to_string = "16")]
    Mhz16,
    /// 320 MHz.
    #[strum(to_string = "320")]
    Mhz320,
}

impl TextForm for Width {
    const WHAT: &'static str = "channel width";
}

/// A signal level in whole dBm, nl80211's (`NL80211_STA_INFO_SIGNAL`,
/// `NL80211_STA_INFO_SIGNAL_AVG`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Signal(i8);

impl Signal {
    /// `dbm` dBm, as nl80211 gives it.
    #[must_use]
    pub const fn from_dbm(dbm: i8) -> Self {
        Self(dbm)
    }

    /// In dBm.
    #[must_use]
    pub const fn dbm(self) -> i8 {
        self.0
    }
}

/// A mesh peer link's state (802.11s's mesh peering management), as nl80211 reports it. The text
/// form is `iw`'s, and `stations.csv`'s `plink`.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PeerLink {
    /// No link yet.
    #[strum(to_string = "LISTEN")]
    Listen,
    /// An open frame sent.
    #[strum(to_string = "OPN_SNT")]
    OpenSent,
    /// An open frame received.
    #[strum(to_string = "OPN_RCVD")]
    OpenReceived,
    /// A confirm frame received.
    #[strum(to_string = "CNF_RCVD")]
    ConfirmReceived,
    /// Established.
    #[strum(to_string = "ESTAB")]
    Established,
    /// Closing.
    #[strum(to_string = "HOLDING")]
    Holding,
    /// Blocked.
    #[strum(to_string = "BLOCKED")]
    Blocked,
}

impl TextForm for PeerLink {
    const WHAT: &'static str = "peer link state";
}

#[cfg(test)]
mod tests;
