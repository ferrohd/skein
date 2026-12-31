// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Channels and frequencies (IEEE 802.11-2020 Annex E), as in `nix/lib/regulatory.nix`.
//!
//! Frequencies are whole kHz, so every value in the plan is exact (e.g. 2483.5 MHz) and
//! comparisons need no tolerance.

use std::fmt;
use std::num::NonZeroU8;
use std::ops::RangeInclusive;

use serde::Deserialize;
use thiserror::Error;

/// A frequency in kHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Khz(u32);

impl Khz {
    /// A frequency of `khz` kHz.
    #[must_use]
    pub const fn from_khz(khz: u32) -> Self {
        Self(khz)
    }

    /// A frequency of `mhz` MHz, if it fits in `u32` kHz (up to 4.29 THz): for a value read at run
    /// time, which [`Khz::from_mhz`] would panic on.
    #[must_use]
    pub const fn checked_from_mhz(mhz: u32) -> Option<Self> {
        match mhz.checked_mul(1000) {
            Some(khz) => Some(Self(khz)),
            None => None,
        }
    }

    /// A frequency of `mhz` MHz.
    ///
    /// # Panics
    /// If the value does not fit in `u32` kHz (above 4.29 THz); only used with constants.
    #[must_use]
    pub const fn from_mhz(mhz: u32) -> Self {
        match Self::checked_from_mhz(mhz) {
            Some(khz) => khz,
            None => panic!("frequency out of range"),
        }
    }

    /// The value in kHz.
    #[must_use]
    pub const fn as_khz(self) -> u32 {
        self.0
    }
}

impl fmt::Display for Khz {
    /// Formats in MHz without trailing zeros, e.g. `2483.5`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (mhz, khz) = (self.0 / 1000, self.0 % 1000);
        if khz == 0 {
            write!(f, "{mhz}")
        } else {
            let frac = format!("{khz:03}");
            write!(f, "{mhz}.{}", frac.trim_end_matches('0'))
        }
    }
}

/// A frequency range `lo`–`hi` (inclusive bounds, `lo <= hi`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FreqRange {
    lo: Khz,
    hi: Khz,
}

impl FreqRange {
    /// The range `lo`–`hi`.
    ///
    /// # Panics
    /// If `lo > hi`; only used with constants and with blocks computed from channels.
    #[must_use]
    pub(crate) const fn new(lo: Khz, hi: Khz) -> Self {
        assert!(lo.0 <= hi.0, "range bounds out of order");
        Self { lo, hi }
    }

    /// The range `lo_mhz`–`hi_mhz` MHz.
    #[must_use]
    pub const fn mhz(lo_mhz: u32, hi_mhz: u32) -> Self {
        Self::new(Khz::from_mhz(lo_mhz), Khz::from_mhz(hi_mhz))
    }

    /// Lower bound.
    #[must_use]
    pub const fn lo(self) -> Khz {
        self.lo
    }

    /// Upper bound.
    #[must_use]
    pub const fn hi(self) -> Khz {
        self.hi
    }

    /// Overlap with positive width: ranges that only share an edge do not overlap, e.g. 132+136
    /// (5650–5690 MHz) does not touch the weather-radar range 5600–5650 MHz (05 §4 A3).
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        self.lo.0 < other.hi.0 && other.lo.0 < self.hi.0
    }

    /// Whether `self` lies completely inside `outer`.
    #[must_use]
    pub const fn is_inside(self, outer: Self) -> bool {
        self.lo.0 >= outer.lo.0 && self.hi.0 <= outer.hi.0
    }
}

impl fmt::Display for FreqRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}–{} MHz", self.lo, self.hi)
    }
}

/// A channel number outside the range the profile types allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{band} channel {value} is outside {min}–{max}")]
pub struct ChannelError {
    band: &'static str,
    value: u64,
    min: u8,
    max: u8,
}

/// IEEE 802.11-2020 Annex E: 2.4 GHz channel n is centred at 2407 + 5n MHz.
const BASE_24: Khz = Khz::from_mhz(2407);
/// IEEE 802.11-2020 Annex E: 5 GHz channel n is centred at 5000 + 5n MHz.
const BASE_5: Khz = Khz::from_mhz(5000);
/// IEEE 802.11-2020 Annex E: 5 MHz between consecutive channel numbers.
const SPACING: Khz = Khz::from_mhz(5);
/// Half of a 20 MHz channel: a block spans from its lowest centre − 10 MHz to its highest
/// centre + 10 MHz (05 §4 conventions, ADR-072).
const HALF_CHANNEL: Khz = Khz::from_mhz(10);

/// Centre of channel `n` above `base`. Saturates instead of wrapping; with the channel ranges of
/// the types (≤ 200) the largest value is 6000 MHz.
#[expect(
    clippy::as_conversions,
    reason = "u8 to u32 widens; From is not callable in a const fn"
)]
const fn centre(base: Khz, n: u8) -> Khz {
    Khz(base.0.saturating_add(SPACING.0.saturating_mul(n as u32)))
}

fn span(a: Khz, b: Khz) -> FreqRange {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    FreqRange::new(
        Khz(lo.0.saturating_sub(HALF_CHANNEL.0)),
        Khz(hi.0.saturating_add(HALF_CHANNEL.0)),
    )
}

/// A 2.4 GHz channel number, 1–13.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "u64")]
pub struct Channel24(NonZeroU8);

impl Channel24 {
    /// The 2.4 GHz channel numbers, 1–13, as the Nix profile types allow
    /// (`nix/lib/profile-types.nix`).
    pub(crate) const RANGE: RangeInclusive<u8> = 1..=13;

    /// The value `n`, if it is in range.
    #[must_use]
    pub const fn new(n: u8) -> Option<Self> {
        match NonZeroU8::new(n) {
            Some(number) if n >= *Self::RANGE.start() && n <= *Self::RANGE.end() => {
                Some(Self(number))
            }
            _ => None,
        }
    }

    /// The channel number.
    #[must_use]
    pub const fn number(self) -> u8 {
        self.0.get()
    }

    /// Centre frequency: 2407 + 5n MHz.
    #[must_use]
    pub const fn centre(self) -> Khz {
        centre(BASE_24, self.number())
    }

    /// The HE40 block of this primary channel and the channel 4 above (05 §2.1, HT40+).
    #[must_use]
    pub fn he40_block(self) -> FreqRange {
        span(
            centre(BASE_24, self.number()),
            centre(BASE_24, self.number().saturating_add(4)),
        )
    }
}

impl TryFrom<u64> for Channel24 {
    type Error = ChannelError;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        u8::try_from(value)
            .ok()
            .filter(|n| Self::RANGE.contains(n))
            .and_then(NonZeroU8::new)
            .map(Self)
            .ok_or(ChannelError {
                band: "2.4 GHz",
                value,
                min: *Self::RANGE.start(),
                max: *Self::RANGE.end(),
            })
    }
}

impl fmt::Display for Channel24 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A 5 GHz channel number, 1–200.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "u64")]
pub struct Channel5(NonZeroU8);

impl Channel5 {
    /// The 5 GHz channel numbers, 1–200, as the Nix profile types allow (ADR-076 item 8).
    pub(crate) const RANGE: RangeInclusive<u8> = 1..=200;

    /// The value `n`, if it is in range.
    #[must_use]
    pub const fn new(n: u8) -> Option<Self> {
        match NonZeroU8::new(n) {
            Some(number) if n >= *Self::RANGE.start() && n <= *Self::RANGE.end() => {
                Some(Self(number))
            }
            _ => None,
        }
    }

    /// The channel number.
    #[must_use]
    pub const fn number(self) -> u8 {
        self.0.get()
    }

    /// Centre frequency: 5000 + 5n MHz.
    #[must_use]
    pub const fn centre(self) -> Khz {
        centre(BASE_5, self.number())
    }
}

impl TryFrom<u64> for Channel5 {
    type Error = ChannelError;

    fn try_from(value: u64) -> Result<Self, Self::Error> {
        u8::try_from(value)
            .ok()
            .filter(|n| Self::RANGE.contains(n))
            .and_then(NonZeroU8::new)
            .map(Self)
            .ok_or(ChannelError {
                band: "5 GHz",
                value,
                min: *Self::RANGE.start(),
                max: *Self::RANGE.end(),
            })
    }
}

impl fmt::Display for Channel5 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Lower channel of a 5 GHz 40 MHz channel: 36 + 8k (36–140) or 149 + 8k (149–173).
const fn is_on_raster_40(n: u8) -> bool {
    (n >= 36 && n <= 140 && n.abs_diff(36).is_multiple_of(8))
        || (n >= 149 && n <= 173 && n.abs_diff(149).is_multiple_of(8))
}

/// A 5 GHz 40 MHz pair `[n, n + 4]` on the 802.11 raster, primary below secondary (`ht40=1`,
/// 04 §4). It holds both channels as its only constructor, `TryFrom<[Channel5; 2]>`, checked
/// them, so no arithmetic can make up a secondary. The derived order is the primary channel's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "[Channel5; 2]")]
pub struct Pair40 {
    primary: Channel5,
    secondary: Channel5,
}

/// Two 5 GHz channels that do not form a 40 MHz pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{0}+{1} is not a 40 MHz pair [n, n + 4] on the 802.11 raster")]
pub struct PairError(u8, u8);

impl TryFrom<[Channel5; 2]> for Pair40 {
    type Error = PairError;

    fn try_from(pair: [Channel5; 2]) -> Result<Self, Self::Error> {
        let [primary, secondary] = pair;
        if primary.number().checked_add(4) == Some(secondary.number())
            && is_on_raster_40(primary.number())
        {
            Ok(Self { primary, secondary })
        } else {
            Err(PairError(primary.number(), secondary.number()))
        }
    }
}

impl Pair40 {
    /// The primary (lower) channel.
    #[must_use]
    pub const fn primary(self) -> Channel5 {
        self.primary
    }

    /// The secondary (upper) channel, 4 above the primary.
    #[must_use]
    pub const fn secondary(self) -> Channel5 {
        self.secondary
    }

    /// The 40 MHz block of the pair.
    #[must_use]
    pub fn block(self) -> FreqRange {
        span(self.primary.centre(), self.secondary().centre())
    }
}

impl fmt::Display for Pair40 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}+{}", self.primary.0, self.secondary().0)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn pair(a: u64, b: u64) -> Result<Pair40, PairError> {
        let ch = |n| Channel5::try_from(n).expect("test channel in range");
        Pair40::try_from([ch(a), ch(b)])
    }

    fn block(a: u64, b: u64) -> FreqRange {
        pair(a, b).expect("valid test pair").block()
    }

    // Expected MHz values are the ones written in 05 §3.2 and §3.4.
    #[test]
    fn blocks_match_the_plan() {
        let ch1 = Channel24::try_from(1).expect("channel 1");
        assert_eq!(ch1.he40_block(), FreqRange::mhz(2402, 2442));
        assert_eq!(block(100, 104), FreqRange::mhz(5490, 5530));
        assert_eq!(block(108, 112), FreqRange::mhz(5530, 5570));
        assert_eq!(block(132, 136), FreqRange::mhz(5650, 5690));
        assert_eq!(block(116, 120), FreqRange::mhz(5570, 5610));
        assert_eq!(block(124, 128), FreqRange::mhz(5610, 5650));
    }

    #[test]
    fn edge_sharing_is_not_overlap() {
        let radar = FreqRange::mhz(5600, 5650);
        assert!(!FreqRange::mhz(5650, 5690).overlaps(radar));
        assert!(FreqRange::mhz(5610, 5650).overlaps(radar));
        assert!(FreqRange::mhz(5570, 5610).overlaps(radar));
    }

    #[test]
    fn channel_ranges_match_the_nix_types() {
        assert!(Channel24::try_from(0).is_err());
        assert!(Channel24::try_from(14).is_err());
        assert!(Channel5::try_from(0).is_err());
        assert!(Channel5::try_from(201).is_err());
        assert!(Channel5::try_from(u64::MAX).is_err());
    }

    /// `new` checks the range in a `const fn`, `TryFrom` with `contains`: both take the same
    /// bytes, the Nix types' channel numbers.
    #[test]
    fn a_byte_is_a_channel_through_new_and_try_from_exactly_when_the_nix_types_allow_it() {
        for n in 0..=u8::MAX {
            let wide = u64::from(n);
            assert_eq!(
                Channel24::new(n).map(Channel24::number),
                (1..=13).contains(&n).then_some(n),
                "{n}"
            );
            assert_eq!(Channel24::try_from(wide).ok(), Channel24::new(n), "{n}");
            assert_eq!(
                Channel5::new(n).map(Channel5::number),
                (1..=200).contains(&n).then_some(n),
                "{n}"
            );
            assert_eq!(Channel5::try_from(wide).ok(), Channel5::new(n), "{n}");
        }
    }

    #[rstest]
    #[case::below_2_4_ghz(Channel24::try_from(0).map(|_| ()), "2.4 GHz channel 0 is outside 1–13")]
    #[case::above_2_4_ghz(Channel24::try_from(14).map(|_| ()), "2.4 GHz channel 14 is outside 1–13")]
    #[case::below_5_ghz(Channel5::try_from(0).map(|_| ()), "5 GHz channel 0 is outside 1–200")]
    #[case::above_5_ghz(Channel5::try_from(201).map(|_| ()), "5 GHz channel 201 is outside 1–200")]
    #[case::the_largest_u64(
        Channel5::try_from(u64::MAX).map(|_| ()),
        "5 GHz channel 18446744073709551615 is outside 1–200"
    )]
    fn a_channel_out_of_range_names_its_band_and_range(
        #[case] result: Result<(), ChannelError>,
        #[case] text: &str,
    ) {
        assert_eq!(result.map_err(|e| e.to_string()), Err(text.to_owned()));
    }

    #[test]
    fn an_absent_channel_takes_no_more_room_than_one() {
        assert_eq!(size_of::<Option<Channel24>>(), 1);
        assert_eq!(size_of::<Option<Channel5>>(), 1);
    }

    #[test]
    fn forty_mhz_pairs_follow_the_raster() {
        assert!(pair(100, 104).is_ok());
        assert!(pair(149, 153).is_ok());
        assert!(pair(173, 177).is_ok());
        assert!(pair(104, 108).is_err(), "off raster");
        assert!(pair(104, 100).is_err(), "primary above secondary");
        assert!(pair(100, 108).is_err(), "not adjacent");
        assert!(pair(144, 148).is_err(), "144 is an upper channel");
        assert_eq!(
            pair(100, 104).map(|p| p.to_string()),
            Ok("100+104".to_owned())
        );
    }

    // u32::MAX kHz is 4_294_967.295 MHz.
    #[rstest]
    #[case::zero(0, Some(0))]
    #[case::channel_1(2412, Some(2_412_000))]
    #[case::the_most_whole_megahertz_that_fit(4_294_967, Some(4_294_967_000))]
    #[case::one_megahertz_more(4_294_968, None)]
    #[case::the_largest_u32(u32::MAX, None)]
    fn a_frequency_in_mhz_is_one_in_khz_up_to_what_a_u32_of_khz_holds(
        #[case] mhz: u32,
        #[case] khz: Option<u32>,
    ) {
        assert_eq!(Khz::checked_from_mhz(mhz), khz.map(Khz::from_khz));
    }

    #[test]
    fn half_megahertz_is_displayed() {
        let band = FreqRange::new(Khz::from_mhz(2400), Khz::from_khz(2_483_500));
        assert_eq!(band.to_string(), "2400–2483.5 MHz");
    }
}
