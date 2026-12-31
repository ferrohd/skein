// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The link settings of both bands: 802.11s and batman-adv (05 §2.1, ADR-040).

use std::fmt;
use std::num::NonZeroU64;
use std::time::Duration;

use serde::Deserialize;
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{Band, PerBand};
use skein_common::units::{Dbm, TimeUnits};

use super::raw::{RawBatman, RawMeshLink};

/// A peering RSSI threshold in whole dBm, as the profile gives it (05 §2.1 `rssiThresholdDbm`,
/// Nix `types.int`) and `wpa_supplicant`'s `mesh_rssi_threshold` takes it (04 §4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(transparent)]
pub struct RssiThreshold(i32);

impl RssiThreshold {
    /// The threshold in dBm.
    #[must_use]
    pub const fn dbm(self) -> i32 {
        self.0
    }

    /// The threshold as a power (saturating at the range of [`Dbm`]).
    #[must_use]
    pub const fn power(self) -> Dbm {
        Dbm::from_hundredths(self.0.saturating_mul(100))
    }
}

impl fmt::Display for RssiThreshold {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} dBm", self.0)
    }
}

/// 802.11s link settings that are profile data (05 §2.1, ADR-040).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSettings {
    beacon_interval: TimeUnits,
    basic_rates_mbps: NonEmpty<NonZeroU64>,
    mcast_rate_mbps: NonZeroU64,
    rssi_threshold: PerBand<RssiThreshold>,
    distance_m: PerBand<NonZeroU64>,
    max_peer_links: NonZeroU64,
    plink_timeouts: Duration,
    max_inactivity: Duration,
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
            plink_timeouts: Duration::from_millis(raw.plink_timeouts_ms.get()),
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

    /// Basic rates in Mb/s (802.11b rates disabled); at least one.
    #[must_use]
    pub const fn basic_rates_mbps(&self) -> &NonEmpty<NonZeroU64> {
        &self.basic_rates_mbps
    }

    /// Multicast rate in Mb/s.
    #[must_use]
    pub const fn mcast_rate_mbps(&self) -> NonZeroU64 {
        self.mcast_rate_mbps
    }

    /// Peering RSSI threshold of `band`.
    #[must_use]
    pub const fn rssi_threshold(&self, band: Band) -> RssiThreshold {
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

    /// The peering retry, confirm and holding timeouts, one value for the three (05 §2.1
    /// `plinkTimeouts`): whole milliseconds, never zero, as `wpa_supplicant` reads its
    /// `dot11Mesh{Retry,Confirm,Holding}Timeout` (2.12.2 `wpa_supplicant/config_ssid.h:594`).
    #[must_use]
    pub const fn plink_timeouts(&self) -> Duration {
        self.plink_timeouts
    }

    /// Mesh peer inactivity timeout.
    #[must_use]
    pub const fn max_inactivity(&self) -> Duration {
        self.max_inactivity
    }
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
