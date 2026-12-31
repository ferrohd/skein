// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The PHY of a transmission attempt (ADR-112): its rate as `mac80211_hwsim` reports it, a rate
//! index with `MAC80211_HWSIM_TX_RC_*` flags, and the time a PPDU at that rate takes on the air,
//! TXTIME. Section numbers refer to IEEE 802.11-2020, unless they name 802.11ax-2021, which 6 GHz's
//! rules come from. The independent reference is `tools/wifi-rates-reference`, whose durations the
//! tests replay (`tests/fixtures/wifi-txtime-v1.json`); wmediumd's patch 0003 computes the same,
//! and each record carries its value, which [`super`] checks against this one.
//!
//! An acknowledged frame also keeps the medium for a SIFS and the receiver's ACK, sent at the
//! control response rate (10.6.6.5.2): the highest basic rate at or below the rate of the frame, or
//! of its non-HT reference rate for an HT or VHT frame, in the frame's modulation class; else the
//! highest mandatory rate of the class that is.
//!
//! A [`Rate`] is one 802.11 has, on the band it was decoded for, which it carries: only
//! [`Rate::decode`] makes one, so its TXTIME follows its own band's rules, and an HT or VHT one
//! holds its `N_DBPS`, whole and above 0, so its TXTIME is always defined.

use std::collections::BTreeSet;
use std::fmt;
use std::num::{NonZeroU8, NonZeroU64};
use std::time::Duration;

use strum::VariantArray;
use thiserror::Error;

use super::units::Octets;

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
/// The most spatial streams of an HT rate (19.1.1) and of a VHT rate (21.1.1).
const HT_STREAMS: u8 = 4;
const VHT_STREAMS: u8 = 8;
/// The highest MCS of an HT stream (19.5) and of a VHT rate (21.5).
const HT_HIGHEST_MCS: u8 = 7;
const VHT_HIGHEST_MCS: u8 = 9;
/// The SERVICE field and the tail of one BCC encoder (bits), as the reference and wmediumd count
/// it: at most one symbol short where 802.11 has more encoders (ADR-117).
const SERVICE_BITS: u64 = 16;
const TAIL_BITS: u64 = 6;
/// An OFDM symbol with the long guard interval (µs).
const SYMBOL_US: u64 = 4;
/// The signal extension of an ERP-OFDM or HT PPDU on 2.4 GHz (µs) (18.3.2.4, 19.4.3).
const SIGNAL_EXTENSION_US: u64 = 6;
/// A VHT PSDU is an A-MPDU: the MPDU's delimiter before the MPDU (21.4.3).
const MPDU_DELIMITER: Octets = Octets::new(4);
/// The word an A-MPDU subframe is padded to (21.4.3): 4 octets.
const A_MPDU_WORD: NonZeroU64 = nonzero(4);
/// A DSSS PPDU's long and short preamble and header (µs) (15.3.6, 16.2.4).
const DSSS_LONG_PREAMBLE_US: u64 = 192;
const DSSS_SHORT_PREAMBLE_US: u64 = 96;
/// An ACK frame (9.3.1.4).
pub(super) const ACK_LENGTH: Octets = Octets::new(14);
/// SIFS on 2.4 GHz (ERP, Table 18-5) and on 5 and 6 GHz (OFDM, Table 17-21) (µs).
const SIFS_2_4_US: u64 = 10;
const SIFS_OFDM_US: u64 = 16;

/// 2.4 GHz's channel 1 (MHz): the first of hwsim's 2.4 GHz table, `hwsim_channels_2ghz`
/// (`drivers/net/wireless/virtual/mac80211_hwsim_main.c`).
const GHZ2_4_FIRST_MHZ: u32 = 2412;
/// 2.4 GHz's channel 14 (MHz): the last of hwsim's 2.4 GHz table.
const GHZ2_4_LAST_MHZ: u32 = 2484;
/// 5 GHz's channel 182 (MHz): the first of 4.9 GHz, which Linux numbers on 5 GHz
/// (`ieee80211_freq_khz_to_channel`, `net/wireless/util.c`).
const GHZ4_9_FIRST_MHZ: u32 = 4910;
/// 5 GHz's channel 196 (MHz): the last of 4.9 GHz, which Linux numbers on 5 GHz.
const GHZ4_9_LAST_MHZ: u32 = 4980;
/// 5 GHz's channel 36 (MHz): the first of hwsim's 5 GHz table, `hwsim_channels_5ghz`.
const GHZ5_FIRST_MHZ: u32 = 5180;
/// 5 GHz's channel 185 (MHz): the last of hwsim's 5 GHz table, after 5.9 GHz's.
const GHZ5_LAST_MHZ: u32 = 5925;
/// 6 GHz's channel 2 (MHz): Linux's (`ieee80211_channel_to_freq_khz`, `net/wireless/util.c`),
/// which hwsim's 6 GHz table lacks.
const GHZ6_CHANNEL_2_MHZ: u32 = 5935;
/// 6 GHz's channel 1 (MHz): the first of hwsim's 6 GHz table, `hwsim_channels_6ghz`.
const GHZ6_FIRST_MHZ: u32 = 5955;
/// 6 GHz's channel 233 (MHz): the last of hwsim's 6 GHz table.
const GHZ6_LAST_MHZ: u32 = 7115;

/// The band a frame went on, by its frequency: what its PHY's rules are. A radio's scans can go on
/// any band hwsim has, whatever band the radio's interface runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spectrum {
    /// 2.4 GHz: DSSS and ERP-OFDM, with the signal extension.
    Ghz2_4,
    /// 5 GHz: OFDM.
    Ghz5,
    /// 6 GHz: OFDM, with neither HT nor VHT (802.11ax-2021 26.17.2.1).
    Ghz6,
}

impl Spectrum {
    /// The band of the channel centred on `mhz`; `None` for a frequency outside every band, as
    /// S1G's and 60 GHz's.
    ///
    /// hwsim reports a frame's channel by its centre (`HWSIM_ATTR_FREQ`, `channel->center_freq`),
    /// and Linux gives a channel the band of the driver's table it is in (`wiphy_register`,
    /// `net/wireless/core.c`), not one of its frequency. So a band runs from the centre of the
    /// first channel of hwsim's table to that of its last, with the channels Linux numbers on the
    /// band outside it:
    /// - 2.4 GHz: channels 1 to 14, 2412 to 2484 MHz;
    /// - 5 GHz: 4.9 GHz's channels 182 to 196, 4910 to 4980 MHz, and channels 36 to 185, 5180 to
    ///   5925 MHz;
    /// - 6 GHz: channel 2, 5935 MHz, and channels 1 to 233, 5955 to 7115 MHz.
    ///
    /// wmediumd and the reference tell only 2.4 GHz, below 3000 MHz, from the rest (`band_2ghz` in
    /// wmediumd's `rates.c`, `two_ghz` in `tools/wifi-rates-reference`): every band here agrees.
    ///
    /// These are bands of the PHY, not 05 A8's regulatory one, which keeps a profile's channels
    /// clear of 6 GHz from 5925 MHz (`sixGhzStart`, `nix/lib/regulatory.nix`): A8 bounds the
    /// spectrum a channel occupies, this the rules of a frame sent on one. Channel 185, centred on
    /// 5925 MHz, is in hwsim's 5 GHz table, so its frames are 5 GHz ones; its 20 MHz reach 5935 MHz,
    /// so A8 keeps it out of every profile.
    #[must_use]
    pub(crate) const fn of_mhz(mhz: u32) -> Option<Self> {
        match mhz {
            GHZ2_4_FIRST_MHZ..=GHZ2_4_LAST_MHZ => Some(Self::Ghz2_4),
            GHZ4_9_FIRST_MHZ..=GHZ4_9_LAST_MHZ | GHZ5_FIRST_MHZ..=GHZ5_LAST_MHZ => Some(Self::Ghz5),
            GHZ6_CHANNEL_2_MHZ | GHZ6_FIRST_MHZ..=GHZ6_LAST_MHZ => Some(Self::Ghz6),
            _ => None,
        }
    }
}

impl fmt::Display for Spectrum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Ghz2_4 => "2.4 GHz",
            Self::Ghz5 => "5 GHz",
            Self::Ghz6 => "6 GHz",
        })
    }
}

/// The DSSS and HR/DSSS rates of 2.4 GHz (all mandatory, 16.3.1), declared in the order of hwsim's
/// rate table, `hwsim_rates` (`drivers/net/wireless/virtual/mac80211_hwsim_main.c`): a rate's
/// index on 2.4 GHz is its position in `VARIANTS`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, VariantArray)]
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

impl fmt::Display for Dsss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mbps1 => "1 Mb/s",
            Self::Mbps2 => "2 Mb/s",
            Self::Mbps5_5 => "5.5 Mb/s",
            Self::Mbps11 => "11 Mb/s",
        })
    }
}

/// The OFDM rates, 6 to 54 Mb/s (Table 17-4), declared in the order of hwsim's rate table after
/// [`Dsss`]'s four: a rate's index is its position in `VARIANTS` on 5 and 6 GHz, whose bands start
/// at the table's fifth rate (`rates + 4`, `mac80211_hwsim_main.c`), and four more on 2.4 GHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, VariantArray)]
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
    /// The rates every OFDM station supports (17.3.1).
    const MANDATORY: [Self; 3] = [Self::Mbps6, Self::Mbps12, Self::Mbps24];

    /// Data bits per symbol, `N_DBPS` (Table 17-4).
    const fn data_bits(self) -> NonZeroU64 {
        match self {
            Self::Mbps6 => const { nonzero(24) },
            Self::Mbps9 => const { nonzero(36) },
            Self::Mbps12 => const { nonzero(48) },
            Self::Mbps18 => const { nonzero(72) },
            Self::Mbps24 => const { nonzero(96) },
            Self::Mbps36 => const { nonzero(144) },
            Self::Mbps48 => const { nonzero(192) },
            Self::Mbps54 => const { nonzero(216) },
        }
    }

    /// Its rate (Mb/s).
    const fn mbps(self) -> u64 {
        match self {
            Self::Mbps6 => 6,
            Self::Mbps9 => 9,
            Self::Mbps12 => 12,
            Self::Mbps18 => 18,
            Self::Mbps24 => 24,
            Self::Mbps36 => 36,
            Self::Mbps48 => 48,
            Self::Mbps54 => 54,
        }
    }

    /// The rate of `mbps` Mb/s, if one.
    fn of_mbps(mbps: u64) -> Option<Self> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|rate| rate.mbps() == mbps)
    }
}

impl fmt::Display for Ofdm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Mb/s", self.mbps())
    }
}

/// `n`, which is not 0: for constants, checked as they are compiled.
const fn nonzero(n: u64) -> NonZeroU64 {
    match NonZeroU64::new(n) {
        Some(n) => n,
        None => panic!("a constant that is 0"),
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

/// A DSSS or HR/DSSS rate with its preamble: 1 Mb/s has the long one alone, HR/DSSS's short
/// preamble going with 2 Mb/s and up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DsssRate {
    rate: Dsss,
    preamble: Preamble,
}

impl DsssRate {
    /// `rate` with `preamble`, or with the long one at 1 Mb/s.
    const fn new(rate: Dsss, preamble: Preamble) -> Self {
        let preamble = match rate {
            Dsss::Mbps1 => Preamble::Long,
            Dsss::Mbps2 | Dsss::Mbps5_5 | Dsss::Mbps11 => preamble,
        };
        Self { rate, preamble }
    }

    /// TXTIME of a PPDU carrying `length` (15.3.6, 16.2.4).
    const fn txtime(self, length: Octets) -> Duration {
        let preamble = match self.preamble {
            Preamble::Long => DSSS_LONG_PREAMBLE_US,
            Preamble::Short => DSSS_SHORT_PREAMBLE_US,
        };
        // Bits at 100 kb/s units: 10 per bit, in µs.
        let data = length
            .bits()
            .saturating_mul(10)
            .div_ceil(self.rate.hundreds_of_kbps());
        Duration::from_micros(preamble.saturating_add(data))
    }
}

/// An HT or VHT PPDU's guard interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuardInterval {
    /// 800 ns: 4-µs symbols.
    Long,
    /// 400 ns: 3.6-µs symbols.
    Short,
}

impl GuardInterval {
    /// The guard interval `flags` say.
    const fn of_flags(flags: u16) -> Self {
        if flags & SHORT_GI == 0 {
            Self::Long
        } else {
            Self::Short
        }
    }
}

/// A VHT channel width (21.1.1).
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
    /// The width `flags` say: the widest of their width flags.
    const fn of_flags(flags: u16) -> Self {
        if flags & WIDTH_160 != 0 {
            Self::Mhz160
        } else if flags & WIDTH_80 != 0 {
            Self::Mhz80
        } else if flags & WIDTH_40 != 0 {
            Self::Mhz40
        } else {
            Self::Mhz20
        }
    }

    /// Its width (MHz).
    const fn mhz(self) -> u16 {
        match self {
            Self::Mhz20 => 20,
            Self::Mhz40 => 40,
            Self::Mhz80 => 80,
            Self::Mhz160 => 160,
        }
    }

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

/// An HT channel width (19.1.1): 20 or 40 MHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HtWidth {
    /// 20 MHz.
    Mhz20,
    /// 40 MHz.
    Mhz40,
}

impl HtWidth {
    /// `width`, if HT has it.
    const fn of(width: Width) -> Option<Self> {
        match width {
            Width::Mhz20 => Some(Self::Mhz20),
            Width::Mhz40 => Some(Self::Mhz40),
            Width::Mhz80 | Width::Mhz160 => None,
        }
    }
}

impl From<HtWidth> for Width {
    fn from(width: HtWidth) -> Self {
        match width {
            HtWidth::Mhz20 => Self::Mhz20,
            HtWidth::Mhz40 => Self::Mhz40,
        }
    }
}

/// An HT or VHT MCS's modulation and code rate (19.5, 21.5), its index 0 to `MAX`: an HT
/// stream's MCS is 0 to 7 ([`HtMcs`]), a VHT rate's 0 to 9 ([`VhtMcs`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mcs<const MAX: u8>(Scheme);

/// The MCS of each stream of an HT rate.
type HtMcs = Mcs<HT_HIGHEST_MCS>;
/// The MCS of a VHT rate.
type VhtMcs = Mcs<VHT_HIGHEST_MCS>;

impl<const MAX: u8> Mcs<MAX> {
    /// MCS `index`, 0 to `MAX`.
    fn new(index: u8) -> Option<Self> {
        const { assert!(MAX <= VHT_HIGHEST_MCS, "802.11's MCSs end at 9") };
        if index > MAX {
            return None;
        }
        Scheme::VARIANTS
            .iter()
            .copied()
            .find(|scheme| scheme.row().index == index)
            .map(Self)
    }

    /// Its row of the MCS tables.
    const fn row(self) -> McsRow {
        self.0.row()
    }
}

/// The modulations and code rates of the MCS tables (19.5 per HT stream, 21.5), in the order of
/// their index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, VariantArray)]
enum Scheme {
    /// BPSK 1/2.
    Bpsk1_2,
    /// QPSK 1/2.
    Qpsk1_2,
    /// QPSK 3/4.
    Qpsk3_4,
    /// 16-QAM 1/2.
    Qam16_1_2,
    /// 16-QAM 3/4.
    Qam16_3_4,
    /// 64-QAM 2/3.
    Qam64_2_3,
    /// 64-QAM 3/4.
    Qam64_3_4,
    /// 64-QAM 5/6.
    Qam64_5_6,
    /// 256-QAM 3/4: VHT's alone.
    Qam256_3_4,
    /// 256-QAM 5/6: VHT's alone.
    Qam256_5_6,
}

/// A scheme's row of the MCS tables (19.5, 21.5), and its non-HT reference rate (Table 10-10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct McsRow {
    /// The MCS index: an HT stream's, or a VHT rate's.
    index: u8,
    /// Coded bits per subcarrier, `N_BPSCS`.
    bits: u64,
    /// The code rate `R`: its numerator and denominator.
    rate: (u64, u64),
    /// The OFDM rate with its modulation and code rate: 64-QAM 5/6 and 256-QAM have none, and
    /// take 54 Mb/s.
    reference: Ofdm,
}

impl Scheme {
    /// Its row: the one table of the MCSs.
    const fn row(self) -> McsRow {
        let (index, bits, rate, reference) = match self {
            Self::Bpsk1_2 => (0, 1, (1, 2), Ofdm::Mbps6),
            Self::Qpsk1_2 => (1, 2, (1, 2), Ofdm::Mbps12),
            Self::Qpsk3_4 => (2, 2, (3, 4), Ofdm::Mbps18),
            Self::Qam16_1_2 => (3, 4, (1, 2), Ofdm::Mbps24),
            Self::Qam16_3_4 => (4, 4, (3, 4), Ofdm::Mbps36),
            Self::Qam64_2_3 => (5, 6, (2, 3), Ofdm::Mbps48),
            Self::Qam64_3_4 => (6, 6, (3, 4), Ofdm::Mbps54),
            Self::Qam64_5_6 => (7, 6, (5, 6), Ofdm::Mbps54),
            Self::Qam256_3_4 => (8, 8, (3, 4), Ofdm::Mbps54),
            Self::Qam256_5_6 => (9, 8, (5, 6), Ofdm::Mbps54),
        };
        McsRow {
            index,
            bits,
            rate,
            reference,
        }
    }
}

/// Spatial streams, 1 to `MAX`: 4 of an HT rate, 8 of a VHT rate. With no STBC, each is a
/// space-time stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Streams<const MAX: u8>(NonZeroU8);

impl<const MAX: u8> Streams<MAX> {
    /// `count` streams, 1 to `MAX`.
    const fn new(count: u8) -> Option<Self> {
        match NonZeroU8::new(count) {
            Some(streams) if count <= MAX => Some(Self(streams)),
            Some(_) | None => None,
        }
    }

    /// How many.
    fn count(self) -> u64 {
        u64::from(self.0.get())
    }

    /// The HT-LTFs or VHT-LTFs they take (Table 19-13, Table 21-13): one for one stream, else the
    /// streams rounded up to even.
    fn ltfs(self) -> u64 {
        match self.count() {
            1 => 1,
            streams => streams.next_multiple_of(2),
        }
    }
}

/// `N_DBPS` of `streams` streams of an MCS's `row` at `width`, as the MCS tables of 19.5 and 21.5
/// have it: the data subcarriers, times the coded bits of each and the code rate, times the
/// streams; `None` when it is not whole, a rate 802.11 leaves out.
fn data_bits(width: Width, row: McsRow, streams: u64) -> Option<NonZeroU64> {
    let (numerator, denominator) = row.rate;
    let coded = width
        .data_subcarriers()
        .checked_mul(row.bits)?
        .checked_mul(streams)?
        .checked_mul(numerator)?;
    match coded.checked_rem(denominator) {
        Some(0) => coded.checked_div(denominator).and_then(NonZeroU64::new),
        Some(_) | None => None,
    }
}

/// An HT rate, mixed format (19.5): MCS 0 to 7 on each of 1 to 4 streams, at 20 or 40 MHz. Only
/// [`Rate::decode`] makes one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HtRate {
    mcs: HtMcs,
    streams: Streams<HT_STREAMS>,
    width: HtWidth,
    guard: GuardInterval,
    /// `N_DBPS`, whole.
    data_bits: NonZeroU64,
}

impl HtRate {
    /// `mcs` on each of `streams` at `width` with `guard`; `None` if its `N_DBPS` is not whole,
    /// which no HT rate's is.
    fn new(
        mcs: HtMcs,
        streams: Streams<HT_STREAMS>,
        width: HtWidth,
        guard: GuardInterval,
    ) -> Option<Self> {
        Some(Self {
            mcs,
            streams,
            width,
            guard,
            data_bits: data_bits(width.into(), mcs.row(), streams.count())?,
        })
    }

    /// The rate of HT MCS `index` (19.5: 8 for each stream past the first, then the MCS of each) at
    /// `width` with `guard`.
    fn decode(index: u8, width: Width, guard: GuardInterval) -> Option<Self> {
        Self::new(
            Mcs::new(index % 8)?,
            Streams::new((index / 8).saturating_add(1))?,
            HtWidth::of(width)?,
            guard,
        )
    }
}

/// A VHT rate (21.5): MCS 0 to 9 on 1 to 8 streams, at 20 to 160 MHz, whose `N_DBPS` is whole. Only
/// [`Rate::decode`] makes one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VhtRate {
    mcs: VhtMcs,
    streams: Streams<VHT_STREAMS>,
    width: Width,
    guard: GuardInterval,
    /// `N_DBPS`, whole.
    data_bits: NonZeroU64,
}

impl VhtRate {
    /// `mcs` on `streams` at `width` with `guard`; `None` if its `N_DBPS` is not whole, as VHT MCS
    /// 9 on one stream at 20 MHz.
    fn new(
        mcs: VhtMcs,
        streams: Streams<VHT_STREAMS>,
        width: Width,
        guard: GuardInterval,
    ) -> Option<Self> {
        Some(Self {
            mcs,
            streams,
            width,
            guard,
            data_bits: data_bits(width, mcs.row(), streams.count())?,
        })
    }

    /// The rate of hwsim's VHT `index`, its streams less one in the high nibble and its MCS in the
    /// low one, at `width` with `guard`.
    fn decode(index: u8, width: Width, guard: GuardInterval) -> Option<Self> {
        Self::new(
            Mcs::new(index & 0x0f)?,
            Streams::new((index >> 4).saturating_add(1))?,
            width,
            guard,
        )
    }
}

/// A rate in one of 802.11's PHYs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phy {
    /// DSSS or HR/DSSS, 2.4 GHz only.
    Dsss(DsssRate),
    /// OFDM (ERP-OFDM on 2.4 GHz).
    Ofdm(Ofdm),
    /// HT, mixed format, not on 6 GHz.
    Ht(HtRate),
    /// VHT, 5 GHz only.
    Vht(VhtRate),
}

/// The rate of a transmission attempt, with the band it went on, whose rules its TXTIME follows.
/// Only [`Rate::decode`] makes one, so its PHY is one its band has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rate {
    phy: Phy,
    spectrum: Spectrum,
}

/// Why a rate index and flags are no rate of the band.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("rate index {index} with flags {flags:#x} on {spectrum}")]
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
    /// [`UnknownRate`] for an index the band has no rate for, an MCS 802.11 leaves out (a
    /// fractional `N_DBPS`, as VHT MCS 9 on one stream at 20 MHz), HT at 80 or 160 MHz, VHT on
    /// 2.4 GHz, which VHT leaves out (21.1.1), or HT or VHT on 6 GHz, which a 6 GHz STA never sends
    /// (802.11ax-2021 26.17.2.1).
    pub(crate) fn decode(index: i8, flags: u16, spectrum: Spectrum) -> Result<Self, UnknownRate> {
        let unknown = UnknownRate {
            index,
            flags,
            spectrum,
        };
        let Ok(raw) = u8::try_from(index) else {
            return Err(unknown);
        };
        let width = Width::of_flags(flags);
        let guard = GuardInterval::of_flags(flags);
        // A 6 GHz STA sends no HT or VHT PPDU (802.11ax-2021 26.17.2.1), and Linux registers no
        // 6 GHz band that has either (`wiphy_register`, net/wireless/core.c).
        let phy = if flags & VHT_MCS != 0 {
            match spectrum {
                Spectrum::Ghz5 => VhtRate::decode(raw, width, guard).map(Phy::Vht),
                Spectrum::Ghz2_4 | Spectrum::Ghz6 => None,
            }
        } else if flags & HT_MCS != 0 {
            match spectrum {
                Spectrum::Ghz2_4 | Spectrum::Ghz5 => HtRate::decode(raw, width, guard).map(Phy::Ht),
                Spectrum::Ghz6 => None,
            }
        } else {
            let mut legacy = usize::from(raw);
            if spectrum == Spectrum::Ghz2_4 {
                if let Some(&rate) = Dsss::VARIANTS.get(legacy) {
                    let preamble = if flags & SHORT_PREAMBLE == 0 {
                        Preamble::Long
                    } else {
                        Preamble::Short
                    };
                    let phy = Phy::Dsss(DsssRate::new(rate, preamble));
                    return Ok(Self { phy, spectrum });
                }
                legacy = legacy.saturating_sub(Dsss::VARIANTS.len());
            }
            Ofdm::VARIANTS.get(legacy).map(|&rate| Phy::Ofdm(rate))
        };
        phy.map(|phy| Self { phy, spectrum }).ok_or(unknown)
    }

    /// The band it went on.
    #[must_use]
    pub(crate) const fn spectrum(self) -> Spectrum {
        self.spectrum
    }

    /// TXTIME of a PPDU carrying an MPDU of `length` at this rate, on its band: 15.3.6 and 16.2.4
    /// (DSSS), 17.4.3 (OFDM), 19.4.3 (HT-mixed), 21.4.3 (VHT), with 2.4 GHz's signal extension.
    #[must_use]
    pub(crate) fn txtime(self, length: Octets) -> Duration {
        let (preamble, guard, data_bits, length) = match self.phy {
            Phy::Dsss(rate) => return rate.txtime(length),
            Phy::Ofdm(rate) => (
                LEGACY_PREAMBLE_US,
                GuardInterval::Long,
                rate.data_bits(),
                length,
            ),
            Phy::Ht(rate) => (
                LEGACY_PREAMBLE_US
                    .saturating_add(HT_SIG_STF_US)
                    .saturating_add(LTF_US.saturating_mul(rate.streams.ltfs())),
                rate.guard,
                rate.data_bits,
                length,
            ),
            Phy::Vht(rate) => (
                LEGACY_PREAMBLE_US
                    .saturating_add(VHT_SIG_A_STF_US)
                    .saturating_add(LTF_US.saturating_mul(rate.streams.ltfs()))
                    .saturating_add(VHT_SIG_B_US),
                rate.guard,
                rate.data_bits,
                length.saturating_add(MPDU_DELIMITER).padded_to(A_MPDU_WORD),
            ),
        };
        let symbols = SERVICE_BITS
            .saturating_add(length.bits())
            .saturating_add(TAIL_BITS)
            .div_ceil(data_bits.get());
        let data = match guard {
            GuardInterval::Long => SYMBOL_US.saturating_mul(symbols),
            // 3.6-µs symbols, the field rounded up to 4 µs.
            GuardInterval::Short => {
                SYMBOL_US.saturating_mul(symbols.saturating_mul(9).div_ceil(10))
            }
        };
        let extension = match self.spectrum {
            Spectrum::Ghz2_4 => SIGNAL_EXTENSION_US,
            Spectrum::Ghz5 | Spectrum::Ghz6 => 0,
        };
        Duration::from_micros(preamble.saturating_add(data).saturating_add(extension))
    }

    /// The rate of the ACK to a frame at this rate, on its band, with `basic` the BSS's basic rates
    /// (10.6.6.5.2).
    #[must_use]
    pub(crate) fn response(self, basic: &BasicRates) -> Self {
        let phy = match self.phy {
            Phy::Dsss(DsssRate { rate, preamble }) => {
                Phy::Dsss(DsssRate::new(basic.dsss_at_most(rate), preamble))
            }
            Phy::Ofdm(rate) => Phy::Ofdm(basic.ofdm_at_most(rate)),
            Phy::Ht(HtRate { mcs, .. }) => Phy::Ofdm(basic.ofdm_at_most(mcs.row().reference)),
            Phy::Vht(VhtRate { mcs, .. }) => Phy::Ofdm(basic.ofdm_at_most(mcs.row().reference)),
        };
        Self {
            phy,
            spectrum: self.spectrum,
        }
    }
}

/// The rate as a log names it, without its band: `5.5 Mb/s DSSS, short preamble`, `24 Mb/s OFDM`,
/// `HT40 MCS 15, long GI` (19.5's index), `VHT80 MCS 9 NSS 2, short GI`.
impl fmt::Display for Rate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let guard = |guard| match guard {
            GuardInterval::Long => "long",
            GuardInterval::Short => "short",
        };
        match self.phy {
            Phy::Dsss(DsssRate { rate, preamble }) => {
                let preamble = match preamble {
                    Preamble::Long => "long",
                    Preamble::Short => "short",
                };
                write!(f, "{rate} DSSS, {preamble} preamble")
            }
            Phy::Ofdm(rate) => write!(f, "{rate} OFDM"),
            Phy::Ht(rate) => {
                // 8 for each stream past the first, then the MCS of each (19.5).
                let index = rate
                    .streams
                    .count()
                    .saturating_sub(1)
                    .saturating_mul(8)
                    .saturating_add(u64::from(rate.mcs.row().index));
                let width = Width::from(rate.width).mhz();
                write!(f, "HT{width} MCS {index}, {} GI", guard(rate.guard))
            }
            Phy::Vht(rate) => write!(
                f,
                "VHT{} MCS {} NSS {}, {} GI",
                rate.width.mhz(),
                rate.mcs.row().index,
                rate.streams.count(),
                guard(rate.guard)
            ),
        }
    }
}

/// SIFS on `spectrum`.
#[must_use]
pub(crate) const fn sifs(spectrum: Spectrum) -> Duration {
    Duration::from_micros(match spectrum {
        Spectrum::Ghz2_4 => SIFS_2_4_US,
        Spectrum::Ghz5 | Spectrum::Ghz6 => SIFS_OFDM_US,
    })
}

/// A BSS's basic rates (the profile's `basic_rates_mbps`, 04 §4.1): those a control response may use,
/// each once, ordered by speed, as the response takes the highest at or below a rate.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct BasicRates {
    dsss: BTreeSet<Dsss>,
    ofdm: BTreeSet<Ofdm>,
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
                1 => rates.dsss.insert(Dsss::Mbps1),
                2 => rates.dsss.insert(Dsss::Mbps2),
                11 => rates.dsss.insert(Dsss::Mbps11),
                _ => rates
                    .ofdm
                    .insert(Ofdm::of_mbps(value).ok_or(UnknownBasicRate(value))?),
            };
        }
        Ok(rates)
    }

    /// The highest basic DSSS or HR/DSSS rate at or below `rate`, else `rate`: every one is
    /// mandatory (16.3.1).
    fn dsss_at_most(&self, rate: Dsss) -> Dsss {
        self.dsss
            .range(..=rate)
            .next_back()
            .copied()
            .unwrap_or(rate)
    }

    /// The highest basic OFDM rate at or below `rate`, else the highest mandatory one.
    fn ofdm_at_most(&self, rate: Ofdm) -> Ofdm {
        self.ofdm
            .range(..=rate)
            .next_back()
            .copied()
            .or_else(|| {
                Ofdm::MANDATORY
                    .iter()
                    .copied()
                    .filter(|&mandatory| mandatory <= rate)
                    .max()
            })
            .unwrap_or(Ofdm::Mbps6)
    }
}

#[cfg(test)]
mod tests;
