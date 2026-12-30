// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The radio vocabulary that pure cores, adapter crates and the simulator share (ADR-178 item 4):
//! the bands ([`Band`], [`PerBand`]) and the mounting ([`Mounting`]); frequencies and channels
//! ([`Khz`], [`FreqRange`], [`Channel24`], [`Channel5`], [`Pair40`]); what the kernel reports of a
//! mesh interface and its peers ([`Width`], [`Signal`], [`PeerLink`], [`Throughput`],
//! [`Bitrate`]); and the multicast groups and ports of 04 §9 ([`groups`]).
//!
//! It builds on no module of skein-common but `name`: the regulatory profiles and the node
//! configuration take its types, not it theirs.

use std::ops::Index;

use serde::Deserialize;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use crate::name::{TextForm, UnknownName};

mod freq;
pub mod groups;
mod rate;

pub use freq::{Channel5, Channel24, ChannelError, FreqRange, Khz, Pair40, PairError};
pub use rate::{Bitrate, Throughput};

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
