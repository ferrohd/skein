// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The rates the kernel measures, in its units: a throughput in kbit/s, batman-adv's estimate or
//! rate control's expectation, and a bitrate in multiples of 100 kbit/s, nl80211's. The metrics'
//! files write each in Mb/s, exactly (ADR-111 item 6): a throughput to the kbit/s, a bitrate to
//! the 100 kbit/s. A flow's rate is another thing: a scenario's input, Mb/s as a float
//! ([`Rate`](skein_sim_model::units::Rate)).

use super::csv::Fixed;

/// A throughput in kbit/s: batman-adv's estimate of a link's (`BATADV_ATTR_THROUGHPUT`), or rate
/// control's expectation of a station's (`NL80211_STA_INFO_EXPECTED_THROUGHPUT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Throughput(u32);

impl Throughput {
    /// `kbps` kbit/s, as the kernel gives it.
    #[must_use]
    pub(crate) const fn from_kbps(kbps: u32) -> Self {
        Self(kbps)
    }

    /// In Mb/s, exactly: to the kbit/s.
    #[must_use]
    pub(super) fn mbps(self) -> Fixed<3> {
        Fixed::from(self.0)
    }
}

/// A bitrate in multiples of 100 kbit/s, as nl80211 gives a station's last one
/// (`NL80211_RATE_INFO_BITRATE32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Bitrate(u32);

impl Bitrate {
    /// `units` times 100 kbit/s, as nl80211 gives it.
    #[must_use]
    pub(crate) const fn from_100kbps(units: u32) -> Self {
        Self(units)
    }

    /// In Mb/s, exactly: to the 100 kbit/s.
    #[must_use]
    pub(super) fn mbps(self) -> Fixed<1> {
        Fixed::from(self.0)
    }
}

#[cfg(test)]
mod tests;
