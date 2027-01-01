// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The link settings of both bands: 802.11s and batman-adv (05 §2.1, ADR-040).

use std::fmt;
use std::num::NonZeroU64;
use std::time::Duration;

use serde::Deserialize;
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{Band, CoverageClass, Mbps, PerBand};
use skein_common::units::{Dbm, Metres, TimeUnits};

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
    basic_rates: NonEmpty<Mbps>,
    mcast_rate: Mbps,
    rssi_threshold: PerBand<RssiThreshold>,
    distance: PerBand<Metres>,
    max_peer_links: NonZeroU64,
    plink_timeouts: Duration,
    max_inactivity: Duration,
}

impl From<RawMeshLink> for LinkSettings {
    fn from(raw: RawMeshLink) -> Self {
        Self {
            beacon_interval: raw.beacon_int_tu,
            basic_rates: raw.basic_rates_mbps,
            mcast_rate: raw.mcast_rate_mbps,
            rssi_threshold: raw.rssi_threshold_dbm,
            distance: raw.distance_m,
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

    /// Basic rates (802.11b rates disabled); at least one.
    #[must_use]
    pub const fn basic_rates(&self) -> &NonEmpty<Mbps> {
        &self.basic_rates
    }

    /// Multicast rate.
    #[must_use]
    pub const fn mcast_rate(&self) -> Mbps {
        self.mcast_rate
    }

    /// Peering RSSI threshold of `band`.
    #[must_use]
    pub const fn rssi_threshold(&self, band: Band) -> RssiThreshold {
        *self.rssi_threshold.get(band)
    }

    /// Coverage-class distance of `band`; the card uses the larger of the two (ADR-063).
    #[must_use]
    pub const fn distance(&self, band: Band) -> Metres {
        *self.distance.get(band)
    }

    /// The node's coverage class (04 §4.2, ADR-063, ADR-210): one value for the card, the class of
    /// the longer of the two bands' distances whichever bands run, as `iw phy set distance`
    /// computes it. A18 keeps both distances of a profile the node trusts within class 255, at
    /// build time (05 §4, ADR-076), so this is that distance's class; a longer distance, which no
    /// such profile has, gets the largest class, 255 (owner decision of 2027-01-01, #974): the
    /// parse refuses no profile data again, and no caller is left with an error it can only drop.
    #[must_use]
    pub fn coverage_class(&self) -> CoverageClass {
        let longest = self.distance(Band::Mesh24).max(self.distance(Band::Mesh5));
        CoverageClass::for_distance(longest).unwrap_or(CoverageClass::LARGEST)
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
