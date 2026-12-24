// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The PHY of a transmission attempt (ADR-112): its rate as `mac80211_hwsim` reports it, a rate
//! index with `MAC80211_HWSIM_TX_RC_*` flags, and the time a PPDU at that rate takes on the air,
//! TXTIME. Section numbers refer to IEEE 802.11-2020. The independent reference is
//! `tools/wifi-rates-reference`, whose durations the tests replay
//! (`tests/fixtures/wifi-txtime-v1.json`); wmediumd's patch 0003 computes the same, and each record
//! carries its value, which [`super`] checks against this one.
//!
//! An acknowledged frame also keeps the medium for a SIFS and the receiver's ACK, sent at the
//! control response rate (10.6.6.5.2): the highest basic rate at or below the rate of the frame, or
//! of its non-HT reference rate for an HT or VHT frame, in the frame's modulation class; else the
//! highest mandatory rate of the class that is.

use std::time::Duration;

use thiserror::Error;

/// `MAC80211_HWSIM_TX_RC_USE_SHORT_PREAMBLE` (`mac80211_hwsim.h`).
const SHORT_PREAMBLE: u16 = 1 << 2;
/// `MAC80211_HWSIM_TX_RC_MCS`: an HT rate.
const HT_MCS: u16 = 1 << 3;
/// `MAC80211_HWSIM_TX_RC_40_MHZ_WIDTH`.
const WIDTH_40: u16 = 1 << 5;
/// `MAC80211_HWSIM_TX_RC_SHORT_GI`.
const SHORT_GI: u16 = 1 << 7;
/// `MAC80211_HWSIM_TX_RC_VHT_MCS`: a VHT rate.
const VHT_MCS: u16 = 1 << 8;
/// `MAC80211_HWSIM_TX_RC_80_MHZ_WIDTH`.
const WIDTH_80: u16 = 1 << 9;
/// `MAC80211_HWSIM_TX_RC_160_MHZ_WIDTH`.
const WIDTH_160: u16 = 1 << 10;

/// L-STF and L-LTF, then L-SIG (µs) (17.4.3).
const LEGACY_PREAMBLE_US: u64 = 16 + 4;
/// HT-SIG and HT-STF (µs) (19.4.3).
const HT_SIG_STF_US: u64 = 8 + 4;
/// VHT-SIG-A and VHT-STF (µs), before the VHT-LTFs (21.4.3).
const VHT_SIG_A_STF_US: u64 = 8 + 4;
/// VHT-SIG-B (µs), after them.
const VHT_SIG_B_US: u64 = 4;
/// An HT-LTF or a VHT-LTF (µs).
const LTF_US: u64 = 4;
/// HT-LTFs per number of space-time streams (Table 19-13).
const HT_LTFS: [u64; 4] = [1, 2, 4, 4];
/// VHT-LTFs per number of space-time streams (Table 21-13).
const VHT_LTFS: [u64; 8] = [1, 2, 4, 4, 6, 6, 8, 8];
/// The SERVICE field and the tail of one BCC encoder (bits).
const SERVICE_BITS: u64 = 16;
const TAIL_BITS: u64 = 6;
/// An OFDM symbol with the long guard interval (µs).
const SYMBOL_US: u64 = 4;
/// The signal extension of an ERP-OFDM or HT PPDU on 2.4 GHz (µs) (18.3.2.4, 19.4.3).
const SIGNAL_EXTENSION_US: u64 = 6;
/// A VHT PSDU is an A-MPDU: the MPDU's delimiter, then padding to 4 octets (21.4.3).
const MPDU_DELIMITER: u64 = 4;
/// A DSSS PPDU's long and short preamble and header (µs) (15.3.6, 16.2.4).
const DSSS_LONG_PREAMBLE_US: u64 = 192;
const DSSS_SHORT_PREAMBLE_US: u64 = 96;
/// An ACK frame (bytes) (9.3.1.4).
pub(super) const ACK_LENGTH: u64 = 14;
/// SIFS on 2.4 GHz (ERP, Table 18-5) and on 5 and 6 GHz (OFDM, Table 17-21) (µs).
const SIFS_2_4_US: u64 = 10;
const SIFS_OFDM_US: u64 = 16;

/// The band a frame went on, by its frequency: what its PHY's rules are. A radio's scans can go on
/// any band hwsim has, whatever band the radio's interface runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spectrum {
    /// 2.4 GHz: DSSS and ERP-OFDM, with the signal extension.
    Ghz2_4,
    /// 5 GHz: OFDM.
    Ghz5,
    /// 6 GHz: OFDM.
    Ghz6,
}

impl Spectrum {
    /// The band of a frame on `mhz`: 2.4 GHz to 2500 MHz, 5 GHz from 4900 to 5900, 6 GHz from 5925
    /// to 7125; `None` for any other.
    #[must_use]
    pub(crate) const fn of_mhz(mhz: u32) -> Option<Self> {
        match mhz {
            2400..=2500 => Some(Self::Ghz2_4),
            4900..=5900 => Some(Self::Ghz5),
            5925..=7125 => Some(Self::Ghz6),
            _ => None,
        }
    }
}

/// The DSSS and HR/DSSS rates of 2.4 GHz, hwsim's first four (all mandatory, 16.3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Dsss {
    /// 1 Mb/s.
    Mbps1,
    /// 2 Mb/s.
    Mbps2,
    /// 5.5 Mb/s.
    Mbps5_5,
    /// 11 Mb/s.
    Mbps11,
}

impl Dsss {
    const ALL: [Self; 4] = [Self::Mbps1, Self::Mbps2, Self::Mbps5_5, Self::Mbps11];

    /// Its rate (100 kb/s).
    const fn hundreds_of_kbps(self) -> u64 {
        match self {
            Self::Mbps1 => 10,
            Self::Mbps2 => 20,
            Self::Mbps5_5 => 55,
            Self::Mbps11 => 110,
        }
    }
}

/// The OFDM rates, 6 to 54 Mb/s (Table 17-4): hwsim's 5 GHz rates, and the next eight on 2.4 GHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Ofdm {
    /// 6 Mb/s (mandatory).
    Mbps6,
    /// 9 Mb/s.
    Mbps9,
    /// 12 Mb/s (mandatory).
    Mbps12,
    /// 18 Mb/s.
    Mbps18,
    /// 24 Mb/s (mandatory).
    Mbps24,
    /// 36 Mb/s.
    Mbps36,
    /// 48 Mb/s.
    Mbps48,
    /// 54 Mb/s.
    Mbps54,
}

impl Ofdm {
    const ALL: [Self; 8] = [
        Self::Mbps6,
        Self::Mbps9,
        Self::Mbps12,
        Self::Mbps18,
        Self::Mbps24,
        Self::Mbps36,
        Self::Mbps48,
        Self::Mbps54,
    ];
    /// The rates every OFDM station supports (17.3.1).
    const MANDATORY: [Self; 3] = [Self::Mbps6, Self::Mbps12, Self::Mbps24];

    /// Data bits per symbol, `N_DBPS` (Table 17-4).
    const fn data_bits(self) -> u64 {
        match self {
            Self::Mbps6 => 24,
            Self::Mbps9 => 36,
            Self::Mbps12 => 48,
            Self::Mbps18 => 72,
            Self::Mbps24 => 96,
            Self::Mbps36 => 144,
            Self::Mbps48 => 192,
            Self::Mbps54 => 216,
        }
    }

    /// The rate of `mbps` Mb/s, if one.
    const fn of_mbps(mbps: u64) -> Option<Self> {
        match mbps {
            6 => Some(Self::Mbps6),
            9 => Some(Self::Mbps9),
            12 => Some(Self::Mbps12),
            18 => Some(Self::Mbps18),
            24 => Some(Self::Mbps24),
            36 => Some(Self::Mbps36),
            48 => Some(Self::Mbps48),
            54 => Some(Self::Mbps54),
            _ => None,
        }
    }
}

/// A DSSS PPDU's preamble.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Preamble {
    /// Long (every rate).
    Long,
    /// Short (2 Mb/s and up).
    Short,
}

/// An HT or VHT PPDU's guard interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuardInterval {
    /// 800 ns: 4-µs symbols.
    Long,
    /// 400 ns: 3.6-µs symbols.
    Short,
}

/// A channel width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Width {
    /// 20 MHz.
    Mhz20,
    /// 40 MHz.
    Mhz40,
    /// 80 MHz.
    Mhz80,
    /// 160 MHz.
    Mhz160,
}

impl Width {
    /// Data subcarriers, `N_SD` (19.3.7, 21.3.7).
    const fn data_subcarriers(self) -> u64 {
        match self {
            Self::Mhz20 => 52,
            Self::Mhz40 => 108,
            Self::Mhz80 => 234,
            Self::Mhz160 => 468,
        }
    }
}

/// An HT or VHT MCS's modulation and coding (19.5, 21.5): MCS 0 to 7 of a stream are HT's, 8
/// and 9 VHT's alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mcs(u8);

impl Mcs {
    /// MCS `index`, 0 to 9.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn new(index: u8) -> Option<Self> {
        if index <= 9 { Some(Self(index)) } else { None }
    }

    /// Coded bits per subcarrier, and the code rate's numerator and denominator.
    const fn row(self) -> (u64, u64, u64) {
        match self.0 {
            0 => (1, 1, 2),
            1 => (2, 1, 2),
            2 => (2, 3, 4),
            3 => (4, 1, 2),
            4 => (4, 3, 4),
            5 => (6, 2, 3),
            6 => (6, 3, 4),
            7 => (6, 5, 6),
            8 => (8, 3, 4),
            // 9: an Mcs is 0 to 9.
            _ => (8, 5, 6),
        }
    }

    /// The OFDM rate with its modulation and coding, its non-HT reference rate (Table 10-10):
    /// 64-QAM 5/6 and 256-QAM's have none, and take 54 Mb/s.
    const fn reference(self) -> Ofdm {
        match self.0 {
            0 => Ofdm::Mbps6,
            1 => Ofdm::Mbps12,
            2 => Ofdm::Mbps18,
            3 => Ofdm::Mbps24,
            4 => Ofdm::Mbps36,
            5 => Ofdm::Mbps48,
            _ => Ofdm::Mbps54,
        }
    }
}

/// The rate of a transmission attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rate {
    /// DSSS or HR/DSSS, 2.4 GHz only.
    Dsss {
        /// The rate.
        rate: Dsss,
        /// The preamble.
        preamble: Preamble,
    },
    /// OFDM (ERP-OFDM on 2.4 GHz).
    Ofdm(Ofdm),
    /// HT, mixed format.
    Ht {
        /// The MCS of each stream, 0 to 7.
        mcs: Mcs,
        /// Spatial streams, 1 to 4.
        streams: u8,
        /// The channel width: 20 or 40 MHz.
        width: Width,
        /// The guard interval.
        guard: GuardInterval,
    },
    /// VHT.
    Vht {
        /// The MCS, 0 to 9.
        mcs: Mcs,
        /// Spatial streams, 1 to 8.
        streams: u8,
        /// The channel width.
        width: Width,
        /// The guard interval.
        guard: GuardInterval,
    },
}

/// Why a rate index and flags are no rate of the band.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("rate index {index} with flags {flags:#x} on {spectrum:?}")]
pub(crate) struct UnknownRate {
    /// The rate index.
    pub(crate) index: i8,
    /// The `MAC80211_HWSIM_TX_RC_*` flags.
    pub(crate) flags: u16,
    /// The band.
    pub(crate) spectrum: Spectrum,
}

impl Rate {
    /// The rate of hwsim's `index` with `flags` on `spectrum`: a legacy rate's index among the band's
    /// rates (on 2.4 GHz the four DSSS rates first), an HT MCS 0 to 31, a VHT rate as its streams
    /// less one in the high nibble and its MCS in the low one.
    ///
    /// # Errors
    /// [`UnknownRate`] for an index the band has no rate for, or an MCS 802.11 leaves out (a
    /// fractional `N_DBPS`, as VHT MCS 9 on one stream at 20 MHz).
    pub(crate) fn decode(index: i8, flags: u16, spectrum: Spectrum) -> Result<Self, UnknownRate> {
        let unknown = UnknownRate {
            index,
            flags,
            spectrum,
        };
        let Ok(raw) = u8::try_from(index) else {
            return Err(unknown);
        };
        let width = if flags & WIDTH_160 != 0 {
            Width::Mhz160
        } else if flags & WIDTH_80 != 0 {
            Width::Mhz80
        } else if flags & WIDTH_40 != 0 {
            Width::Mhz40
        } else {
            Width::Mhz20
        };
        let guard = if flags & SHORT_GI == 0 {
            GuardInterval::Long
        } else {
            GuardInterval::Short
        };
        let rate = if flags & VHT_MCS != 0 {
            let mcs = raw & 0x0f;
            if mcs > 9 {
                return Err(unknown);
            }
            Self::Vht {
                mcs: Mcs(mcs),
                streams: (raw >> 4).saturating_add(1),
                width,
                guard,
            }
        } else if flags & HT_MCS != 0 {
            let streams = (raw / 8).saturating_add(1);
            if streams > 4 {
                return Err(unknown);
            }
            Self::Ht {
                mcs: Mcs(raw % 8),
                streams,
                width,
                guard,
            }
        } else {
            let mut legacy = usize::from(raw);
            if spectrum == Spectrum::Ghz2_4 {
                if let Some(&rate) = Dsss::ALL.get(legacy) {
                    let preamble = if rate != Dsss::Mbps1 && flags & SHORT_PREAMBLE != 0 {
                        Preamble::Short
                    } else {
                        Preamble::Long
                    };
                    return Ok(Self::Dsss { rate, preamble });
                }
                legacy = legacy.saturating_sub(Dsss::ALL.len());
            }
            return Ofdm::ALL
                .get(legacy)
                .map(|&rate| Self::Ofdm(rate))
                .ok_or(unknown);
        };
        if rate.data_bits().is_none() {
            return Err(unknown);
        }
        Ok(rate)
    }

    /// Data bits per OFDM symbol, `N_DBPS`; `None` for DSSS, or an HT or VHT rate whose `N_DBPS`
    /// would be fractional.
    fn data_bits(self) -> Option<u64> {
        let (mcs, streams, width) = match self {
            Self::Dsss { .. } => return None,
            Self::Ofdm(rate) => return Some(rate.data_bits()),
            Self::Ht {
                mcs,
                streams,
                width,
                ..
            }
            | Self::Vht {
                mcs,
                streams,
                width,
                ..
            } => (mcs, streams, width),
        };
        let (bits, numerator, denominator) = mcs.row();
        let coded = width
            .data_subcarriers()
            .saturating_mul(bits)
            .saturating_mul(u64::from(streams))
            .saturating_mul(numerator);
        match coded.checked_rem(denominator) {
            Some(0) => coded.checked_div(denominator),
            _ => None,
        }
    }

    /// TXTIME of a PPDU carrying an MPDU of `length` bytes at this rate on `spectrum`: 15.3.6 and 16.2.4
    /// (DSSS), 17.4.3 (OFDM), 19.4.3 (HT-mixed), 21.4.3 (VHT), with 2.4 GHz's signal extension.
    #[must_use]
    pub(crate) fn txtime(self, length: u64, spectrum: Spectrum) -> Duration {
        let bits = length.saturating_mul(8);
        let (preamble, guard, length) = match self {
            Self::Dsss { rate, preamble } => {
                let preamble = match preamble {
                    Preamble::Long => DSSS_LONG_PREAMBLE_US,
                    Preamble::Short => DSSS_SHORT_PREAMBLE_US,
                };
                // 8 bits per byte at 100 kb/s units: 80 per byte, in µs.
                let data = bits.saturating_mul(10).div_ceil(rate.hundreds_of_kbps());
                return Duration::from_micros(preamble.saturating_add(data));
            }
            Self::Ofdm(_) => (LEGACY_PREAMBLE_US, GuardInterval::Long, length),
            Self::Ht { streams, guard, .. } => (
                LEGACY_PREAMBLE_US
                    .saturating_add(HT_SIG_STF_US)
                    .saturating_add(LTF_US.saturating_mul(ltfs(&HT_LTFS, streams))),
                guard,
                length,
            ),
            Self::Vht { streams, guard, .. } => (
                LEGACY_PREAMBLE_US
                    .saturating_add(VHT_SIG_A_STF_US)
                    .saturating_add(LTF_US.saturating_mul(ltfs(&VHT_LTFS, streams)))
                    .saturating_add(VHT_SIG_B_US),
                guard,
                length
                    .saturating_add(MPDU_DELIMITER)
                    .div_ceil(4)
                    .saturating_mul(4),
            ),
        };
        // An HT or VHT rate that decoded has whole data bits per symbol.
        let data_bits = self.data_bits().unwrap_or(1);
        let symbols = SERVICE_BITS
            .saturating_add(length.saturating_mul(8))
            .saturating_add(TAIL_BITS)
            .div_ceil(data_bits);
        let data = match guard {
            GuardInterval::Long => SYMBOL_US.saturating_mul(symbols),
            // 3.6-µs symbols, the field rounded up to 4 µs.
            GuardInterval::Short => {
                SYMBOL_US.saturating_mul(symbols.saturating_mul(9).div_ceil(10))
            }
        };
        let extension = match spectrum {
            Spectrum::Ghz2_4 => SIGNAL_EXTENSION_US,
            Spectrum::Ghz5 | Spectrum::Ghz6 => 0,
        };
        Duration::from_micros(preamble.saturating_add(data).saturating_add(extension))
    }

    /// The rate of the ACK to a frame at this rate, with `basic` the BSS's basic rates (10.6.6.5.2).
    #[must_use]
    pub(crate) fn response(self, basic: &BasicRates) -> Self {
        match self {
            Self::Dsss { rate, preamble } => {
                // Every DSSS and HR/DSSS rate is mandatory: one at or below the frame's always is.
                let rate = basic
                    .dsss
                    .iter()
                    .copied()
                    .filter(|&basic| basic <= rate)
                    .max()
                    .unwrap_or(rate);
                Self::Dsss { rate, preamble }
            }
            Self::Ofdm(rate) => Self::Ofdm(basic.ofdm_at_most(rate)),
            Self::Ht { mcs, .. } | Self::Vht { mcs, .. } => {
                Self::Ofdm(basic.ofdm_at_most(mcs.reference()))
            }
        }
    }
}

/// The LTFs of `streams` from `table`, the most for any more.
fn ltfs(table: &[u64], streams: u8) -> u64 {
    let index = usize::from(streams.saturating_sub(1));
    table
        .get(index)
        .or_else(|| table.last())
        .copied()
        .unwrap_or(1)
}

/// SIFS on `spectrum`.
#[must_use]
pub(crate) const fn sifs(spectrum: Spectrum) -> Duration {
    Duration::from_micros(match spectrum {
        Spectrum::Ghz2_4 => SIFS_2_4_US,
        Spectrum::Ghz5 | Spectrum::Ghz6 => SIFS_OFDM_US,
    })
}

/// A BSS's basic rates (the profile's `basic_rates_mbps`, 04 §4.1): those a control response may use.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct BasicRates {
    dsss: Vec<Dsss>,
    ofdm: Vec<Ofdm>,
}

/// A basic rate that is no legacy rate of 802.11.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{0} Mb/s is no 802.11 legacy rate")]
pub struct UnknownBasicRate(pub(crate) u64);

impl BasicRates {
    /// The basic rates of `mbps`, each in Mb/s.
    ///
    /// # Errors
    /// [`UnknownBasicRate`] for a value that is no 802.11 legacy rate in whole Mb/s.
    pub(crate) fn of_mbps(mbps: impl IntoIterator<Item = u64>) -> Result<Self, UnknownBasicRate> {
        let mut rates = Self::default();
        for value in mbps {
            match value {
                1 => rates.dsss.push(Dsss::Mbps1),
                2 => rates.dsss.push(Dsss::Mbps2),
                11 => rates.dsss.push(Dsss::Mbps11),
                _ => rates
                    .ofdm
                    .push(Ofdm::of_mbps(value).ok_or(UnknownBasicRate(value))?),
            }
        }
        Ok(rates)
    }

    /// The highest basic OFDM rate at or below `rate`, else the highest mandatory one.
    fn ofdm_at_most(&self, rate: Ofdm) -> Ofdm {
        let at_most = |rates: &[Ofdm]| rates.iter().copied().filter(|&r| r <= rate).max();
        at_most(&self.ofdm)
            .or_else(|| at_most(&Ofdm::MANDATORY))
            .unwrap_or(Ofdm::Mbps6)
    }
}

#[cfg(test)]
mod tests;
