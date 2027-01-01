// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a value per band, of the text forms of a channel's width, a peer link's state and a
//! mounting, of a TX level, and of an interface index read from netlink. The text forms of `Band`
//! and `ProfileName` are tested with the profiles'.

use proptest::prelude::*;
use rstest::rstest;
use serde_json::{Value, json};

use super::*;
use crate::testing::assert_text_forms;

#[test]
fn a_value_per_band_is_total_and_keyed_by_band() {
    let names = PerBand::from_fn(|band| band.to_string());
    assert_eq!(names[Band::Mesh24], "mesh24");
    assert_eq!(names.get(Band::Mesh5), "mesh5");
    let lengths = names.clone().map(|name| name.len());
    assert_eq!(lengths, PerBand::new(6, 5));
    let listed: Vec<(Band, usize)> = lengths.iter().map(|(band, &n)| (band, n)).collect();
    assert_eq!(
        listed,
        [(Band::Mesh24, 6), (Band::Mesh5, 5)],
        "VARIANTS order"
    );
    let parsed: PerBand<u8> =
        serde_json::from_value(json!({ "mesh24": 1, "mesh5": 2 })).expect("both bands");
    assert_eq!(parsed, PerBand::new(1, 2));
    assert_eq!(
        serde_json::from_value::<Band>(json!("mesh5")).ok(),
        Some(Band::Mesh5)
    );
    assert!(serde_json::from_value::<Band>(json!("mesh6")).is_err());
}

#[rstest]
#[case::a_missing_band(json!({ "mesh24": 1 }))]
#[case::an_extra_band(json!({ "mesh24": 1, "mesh5": 2, "mesh6": 3 }))]
fn a_value_per_band_has_every_band_and_no_other(#[case] missing_or_extra: Value) {
    assert!(serde_json::from_value::<PerBand<u8>>(missing_or_extra).is_err());
}

#[test]
fn every_width_is_read_by_its_mhz_or_name_and_written_with_it() {
    assert_text_forms::<Width>(&[
        "20-noht", "20", "40", "80", "80+80", "160", "5", "10", "1", "2", "4", "8", "16", "320",
    ]);
}

#[test]
fn every_peer_link_state_is_read_by_its_iw_name_and_written_with_it() {
    assert_text_forms::<PeerLink>(&[
        "LISTEN", "OPN_SNT", "OPN_RCVD", "CNF_RCVD", "ESTAB", "HOLDING", "BLOCKED",
    ]);
}

/// Position of each variant in `VARIANTS`; the exhaustive match stops compiling when one is added.
fn mounting_index(m: Mounting) -> usize {
    match m {
        Mounting::Ground => 0,
        Mounting::Uas => 1,
    }
}

#[test]
fn mounting_names_round_trip() {
    for (i, &m) in Mounting::VARIANTS.iter().enumerate() {
        assert_eq!(mounting_index(m), i, "Mounting::VARIANTS order");
    }
    assert_text_forms::<Mounting>(&["ground", "uas"]);
    assert!("Ground".parse::<Mounting>().is_err());
}

#[rstest]
#[case::zero(0, 0)]
#[case::just_below_1_dbm(99, 0)]
#[case::just_below_24_dbm(2399, 23)]
#[case::exactly_24_dbm(2400, 24)]
#[case::the_highest_level(25_500, 255)]
#[case::more_than_the_highest_level(u32::MAX, 255)]
fn tx_levels_are_whole_non_negative_dbm(#[case] mbm: u32, #[case] dbm: u8) {
    assert_eq!(TxLevel::from_mbm_floor(mbm).dbm(), dbm);
}

/// A16 and ADR-080: no level below 0 dBm, else the whole dBm at or below the power, up to the
/// highest level.
#[rstest]
#[case::the_lowest_power(i32::MIN, None)]
#[case::just_below_0_dbm(-1, None)]
#[case::zero(0, Some(0))]
#[case::just_below_1_dbm(99, Some(0))]
#[case::exactly_1_dbm(100, Some(1))]
#[case::a_fractional_power(1550, Some(15))]
#[case::the_highest_level(25_500, Some(255))]
#[case::just_below_256_dbm(25_599, Some(255))]
#[case::the_first_power_past_the_highest_level(25_600, Some(255))]
#[case::the_highest_power(i32::MAX, Some(255))]
fn a_power_floors_to_a_level_from_0_dbm_up(#[case] hundredths: i32, #[case] dbm: Option<u8>) {
    let level = TxLevel::floor(Dbm::from_hundredths(hundredths));
    assert_eq!(level.map(TxLevel::dbm), dbm);
}

proptest! {
    /// The whole-dBm floor is the step of the TX power formula it replaced, A16's check of at
    /// least 0 dBm and the floor of the power's hundredths, for every power.
    #[test]
    fn a_powers_floor_is_the_formulas_old_check_and_floor(hundredths in any::<i32>()) {
        let power = Dbm::from_hundredths(hundredths);
        let old = (power >= Dbm::ZERO)
            .then(|| TxLevel::from_mbm_floor(power.hundredths().unsigned_abs()));
        prop_assert_eq!(TxLevel::floor(power), old);
    }

    /// The level is the highest whole dBm at or below the power, below 256 dBm, and there is one
    /// exactly from 0 dBm up.
    #[test]
    fn a_powers_floor_is_the_highest_level_at_or_below_it(hundredths in -1_000..=30_000_i32) {
        let power = Dbm::from_hundredths(hundredths);
        match TxLevel::floor(power) {
            None => prop_assert!(hundredths < 0),
            Some(level) => {
                prop_assert!(level.power() <= power);
                let next = i32::from(level.dbm()).saturating_add(1).saturating_mul(100);
                prop_assert!(level == TxLevel::from_dbm(u8::MAX) || hundredths < next);
            }
        }
    }
}

#[test]
fn a_tx_level_is_its_dbm_in_mbm_in_the_power_and_in_text() {
    let level = TxLevel::from_dbm(22);
    assert_eq!(level.mbm(), 2200);
    assert_eq!(level.power(), Dbm::from_whole(22));
    assert_eq!(level.to_string(), "22 dBm");
}

// A distance is at least 1 m (`Metres`), as the profile's `distanceM` (Nix `types.ints.positive`).
#[rstest]
#[case::one_metre(1, 1)]
#[case::one_class_exactly(450, 1)]
#[case::just_past_one_class(451, 2)]
#[case::the_mesh5_default(3000, 7)]
#[case::the_mesh24_default(5000, 12)]
#[case::the_last_class(114_750, 255)]
fn a_distance_gives_the_coverage_class_iw_sets(#[case] n: u64, #[case] class: u8) {
    assert_eq!(
        CoverageClass::for_distance(crate::testing::metres(n)),
        CoverageClass::new(class)
    );
}

/// A rate reads as the count of Mb/s it wraps, the profile's `basicRatesMbps` and `mcastRateMbps`
/// as before it had a type of its own: the same values, the same refusals and messages (ADR-076).
#[rstest]
#[case::one("1")]
#[case::the_plans_multicast_rate("24")]
#[case::the_longest("18446744073709551615")]
#[case::zero("0")]
#[case::negative("-1")]
#[case::a_fraction("5.5")]
#[case::a_string("\"24\"")]
#[case::past_u64("18446744073709551616")]
fn a_rate_reads_as_its_count_of_mbps(#[case] json: &str) {
    let read = |json| {
        serde_json::from_str::<Mbps>(json)
            .map(Mbps::get)
            .map_err(|e| e.to_string())
    };
    let count = serde_json::from_str::<std::num::NonZeroU64>(json).map_err(|e| e.to_string());
    assert_eq!(read(json), count);
}

#[test]
fn the_largest_class_is_the_last_distances() {
    assert_eq!(
        CoverageClass::for_distance(crate::testing::metres(114_750)),
        CoverageClass::LARGEST
    );
    assert_eq!(CoverageClass::LARGEST.get(), 255);
}

#[rstest]
#[case::just_past_the_last_class(114_751)]
#[case::the_longest(u64::MAX)]
fn a_distance_past_class_255_gets_the_largest_class(#[case] n: u64) {
    assert_eq!(
        CoverageClass::for_distance(crate::testing::metres(n)),
        CoverageClass::LARGEST
    );
}

proptest! {
    #[test]
    fn a_netlink_index_is_an_interface_unless_it_is_0_and_reads_back(
        // 0 drawn half the time: `any` alone almost never draws it.
        index in prop_oneof![Just(0_u32), any::<u32>()],
    ) {
        let read = IfIndex::try_from(index).map(u32::from).ok();
        prop_assert_eq!(read, (index != 0).then_some(index));
    }
}
