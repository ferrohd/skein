// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the frequencies, the 40 MHz pairs and the blocks, against 05 §3.2 and §3.4.

use proptest::prelude::*;
use rstest::rstest;

use super::*;
use crate::testing::freq_range;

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
    assert_eq!(ch1.he40_block(), freq_range(2402, 2442));
    assert_eq!(block(100, 104), freq_range(5490, 5530));
    assert_eq!(block(108, 112), freq_range(5530, 5570));
    assert_eq!(block(132, 136), freq_range(5650, 5690));
    assert_eq!(block(116, 120), freq_range(5570, 5610));
    assert_eq!(block(124, 128), freq_range(5610, 5650));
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

#[rstest]
#[case::whole_megahertz(2_412_000, "2412")]
#[case::tenths(2_483_500, "2483.5")]
#[case::hundredths(5_180_250, "5180.25")]
#[case::hundredths_after_a_zero(5_180_050, "5180.05")]
#[case::thousandths(5_180_125, "5180.125")]
#[case::thousandths_after_zeros(5_180_005, "5180.005")]
#[case::below_a_megahertz(500, "0.5")]
fn a_frequency_prints_in_megahertz_without_trailing_zeros(#[case] khz: u32, #[case] text: &str) {
    assert_eq!(Khz::from_khz(khz).to_string(), text);
}

proptest! {
    /// Every frequency prints as whole MHz and at most three decimals, the last of them not 0, and
    /// the text reads back to its kHz.
    #[test]
    fn a_frequency_prints_as_exact_megahertz_without_trailing_zeros(khz: u32) {
        let text = Khz::from_khz(khz).to_string();
        let (mhz, decimals) = text.split_once('.').unwrap_or((&text, ""));
        prop_assert!(decimals.len() <= 3, "{}", text);
        prop_assert!(!decimals.ends_with('0'), "{}", text);
        let thousandths: u64 = format!("{decimals:0<3}").parse().expect("decimals are digits");
        let mhz: u64 = mhz.parse().expect("whole MHz are digits");
        let read_back = mhz.checked_mul(1000).and_then(|k| k.checked_add(thousandths));
        prop_assert_eq!(read_back, Some(u64::from(khz)));
    }
}
