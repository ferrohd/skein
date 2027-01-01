// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The rates the kernel measures, in its units: a throughput in kbit/s, batman-adv's estimate or
//! rate control's expectation, and a bitrate in multiples of 100 kbit/s, nl80211's. Each gives its
//! value as the kernel gave it; the simulator's metrics files write it in Mb/s, exactly (ADR-111
//! item 6). A mesh's configured rates are whole Mb/s ([`Mbps`]), as the profile gives them. A
//! flow's rate is another thing: a scenario's input, Mb/s as a float (skein-sim-model's `Rate`).

use std::num::NonZeroU64;

use serde::Deserialize;

/// A rate in whole Mb/s, at least 1: a mesh's basic or multicast rate as the profile gives it
/// (05 §2.1 `basicRatesMbps`, `mcastRateMbps`, Nix `types.ints.positive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(transparent)]
pub struct Mbps(NonZeroU64);

impl Mbps {
    /// `mbps` Mb/s.
    #[must_use]
    pub const fn new(mbps: NonZeroU64) -> Self {
        Self(mbps)
    }

    /// The rate in Mb/s.
    #[must_use]
    pub const fn get(self) -> NonZeroU64 {
        self.0
    }
}

/// A throughput in kbit/s: batman-adv's estimate of a link's (`BATADV_ATTR_THROUGHPUT`), or rate
/// control's expectation of a station's (`NL80211_STA_INFO_EXPECTED_THROUGHPUT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Throughput(u32);

impl Throughput {
    /// `kbps` kbit/s, as the kernel gives it.
    #[must_use]
    pub const fn from_kbps(kbps: u32) -> Self {
        Self(kbps)
    }

    /// In kbit/s, as the kernel gave it.
    #[must_use]
    pub const fn kbps(self) -> u32 {
        self.0
    }
}

/// A bitrate in multiples of 100 kbit/s, as nl80211 gives a station's last one
/// (`NL80211_RATE_INFO_BITRATE32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bitrate(u32);

impl Bitrate {
    /// `units` times 100 kbit/s, as nl80211 gives it.
    #[must_use]
    pub const fn from_100kbps(units: u32) -> Self {
        Self(units)
    }

    /// In multiples of 100 kbit/s, as nl80211 gave it.
    #[must_use]
    pub const fn units_of_100kbps(self) -> u32 {
        self.0
    }
}
