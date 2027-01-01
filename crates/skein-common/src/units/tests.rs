// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use proptest::prelude::*;
use rstest::rstest;

use super::*;

fn dbm(value: f64) -> i32 {
    Dbm::try_from(value).expect("finite").hundredths()
}

fn dbi(value: f64) -> i32 {
    Dbi::try_from(value).expect("finite").hundredths()
}

fn db(value: f64) -> i32 {
    Db::try_from(value).expect("finite").hundredths()
}

#[rstest]
#[case::not_a_number(f64::NAN)]
#[case::infinity(f64::INFINITY)]
#[case::negative_infinity(f64::NEG_INFINITY)]
fn non_finite_values_are_rejected_by_every_unit(#[case] value: f64) {
    assert!(Dbm::try_from(value).is_err(), "dBm");
    assert!(Dbi::try_from(value).is_err(), "dBi");
    assert!(Db::try_from(value).is_err(), "dB");
}

#[test]
fn negative_gain_and_loss_are_values_not_type_errors() {
    assert_eq!(dbi(-1.0), -100);
    assert_eq!(db(-0.5), -50);
}

// Text as in node.toml. 2.15, 0.24 and -0.05 parse below their value and 4.9, 2.24, 0.1, 1e-2 and
// 20.10 above it: as binary values, the first would lose a hundredth in dBm and dB (rounded down),
// the others gain one in dBi (rounded up).
#[rstest]
#[case::one_decimal("4.9", 490)]
#[case::two_decimals("2.15", 215)]
#[case::a_gain_floats_get_wrong("2.24", 224)]
#[case::a_loss_floats_get_wrong("0.24", 24)]
#[case::one_tenth("0.1", 10)]
#[case::a_whole_number("27", 2700)]
#[case::negative_hundredths("-0.05", -5)]
#[case::a_negative_whole_number("-80", -8000)]
#[case::an_exponent("1e-2", 1)]
#[case::a_trailing_zero("20.10", 2010)]
fn decimals_as_written_are_exact(
    #[case] text: &str,
    #[case] hundredths: i32,
    #[values(dbm, dbi, db)] hundredths_of: fn(f64) -> i32,
) {
    let value: f64 = text.parse().expect("a number");
    assert_eq!(hundredths_of(value), hundredths);
}

#[rstest]
#[case::a_thousandth_above_a_hundredth(5.001, 500, 501, 500)]
#[case::nine_thousandths_above_a_hundredth(5.009, 500, 501, 500)]
#[case::halfway_between_two_hundredths(0.125, 12, 13, 12)]
#[case::a_thousandth_below_zero(-0.001, -1, 0, -1)]
#[case::halfway_between_two_negative_hundredths(-2.155, -216, -215, -216)]
#[case::the_positive_value_nearest_zero(5e-324, 0, 1, 0)]
#[case::the_negative_value_nearest_zero(-5e-324, -1, 0, -1)]
fn finer_values_round_to_the_side_of_less_tx_power(
    #[case] value: f64,
    #[case] dbm_hundredths: i32,
    #[case] dbi_hundredths: i32,
    #[case] db_hundredths: i32,
) {
    assert_eq!(dbm(value), dbm_hundredths, "dBm rounds down");
    assert_eq!(dbi(value), dbi_hundredths, "dBi rounds up");
    assert_eq!(db(value), db_hundredths, "dB rounds down");
}

#[rstest]
#[case::far_above(1e300, i32::MAX)]
#[case::the_largest_finite_value(f64::MAX, i32::MAX)]
#[case::far_below(-1e300, i32::MIN)]
#[case::a_hundredth_above_the_largest(21_474_836.48, i32::MAX)]
#[case::just_below_the_largest(21_474_836.469_9, i32::MAX - 1)]
#[case::the_smallest_exactly(-21_474_836.48, i32::MIN)]
#[case::just_above_the_smallest(-21_474_836.469_9, i32::MIN + 1)]
fn out_of_range_values_saturate(#[case] value: f64, #[case] expected: i32) {
    assert_eq!(db(value), expected);
}

#[rstest]
#[case::one_decimal(1750, "17.5 dBm")]
#[case::a_whole_number(1800, "18 dBm")]
#[case::two_decimals(215, "2.15 dBm")]
#[case::a_negative_half(-50, "-0.5 dBm")]
#[case::negative_hundredths(-5, "-0.05 dBm")]
#[case::zero(0, "0 dBm")]
#[case::the_smallest_value(i32::MIN, "-21474836.48 dBm")]
fn display_shows_the_exact_value(#[case] hundredths: i32, #[case] text: &str) {
    assert_eq!(Dbm::from_hundredths(hundredths).to_string(), text);
}

#[test]
fn display_and_debug_show_each_units_own_symbol() {
    assert_eq!(Dbi::from_hundredths(215).to_string(), "2.15 dBi");
    assert_eq!(format!("{:?}", Db::from_whole(3)), "3 dB");
}

#[test]
fn the_formula_arithmetic_works_in_hundredths_and_saturates() {
    let eirp = Dbm::from_whole(20);
    let gain = Dbi::try_from(2.24).expect("finite");
    let loss = Db::try_from(0.24).expect("finite");
    assert_eq!(eirp - gain + loss, Dbm::from_whole(18), "05 §2.3, exactly");
    assert_eq!(
        Dbm::from_whole(15) + gain - loss,
        Dbm::from_whole(17),
        "EIRP estimate"
    );
    assert_eq!(
        Dbm::from_hundredths(i32::MAX) + Db::from_whole(1),
        Dbm::from_hundredths(i32::MAX)
    );
    assert_eq!(
        Dbm::from_hundredths(i32::MIN) - Dbi::from_whole(1),
        Dbm::from_hundredths(i32::MIN)
    );
    assert!(Dbm::from_whole(-1) < Dbm::ZERO);
}

#[test]
fn two_powers_differ_by_a_ratio() {
    let received = Dbm::try_from(-75.09).expect("finite");
    assert_eq!(
        received - Dbm::from_whole(-91),
        Db::try_from(15.91).expect("finite"),
        "an SNR"
    );
    assert_eq!(
        Dbm::from_hundredths(i32::MIN) - Dbm::from_whole(1),
        Db::from_hundredths(i32::MIN)
    );
}

#[test]
fn a_cable_loss_lowers_the_antenna_gain_seen_from_the_card() {
    let gain = Dbi::try_from(5.5).expect("finite");
    assert_eq!(
        gain - Db::try_from(1.25).expect("finite"),
        Dbi::from_hundredths(425)
    );
    assert_eq!(Dbi::from_whole(2) - Db::from_whole(3), Dbi::from_whole(-1));
    assert_eq!(
        Dbi::from_hundredths(i32::MIN) - Db::from_whole(1),
        Dbi::from_hundredths(i32::MIN)
    );
}

#[test]
fn json_integers_and_fractions_parse() {
    let whole: Dbm = serde_json::from_str("27").expect("integer dBm parses");
    let half: Dbm = serde_json::from_str("20.5").expect("fractional dBm parses");
    assert_eq!(whole, Dbm::from_whole(27));
    assert_eq!(half.hundredths(), 2050);
}

/// A distance reads as the count of metres it wraps, the profile's `distanceM` as before it had a
/// type of its own: the same values, the same refusals and messages (ADR-076: no new refusal).
#[rstest]
#[case::one_metre("1")]
#[case::the_plans_distance("5000")]
#[case::the_longest("18446744073709551615")]
#[case::zero("0")]
#[case::negative("-1")]
#[case::a_fraction("1.5")]
#[case::a_string("\"5000\"")]
#[case::past_u64("18446744073709551616")]
fn a_distance_reads_as_its_count_of_metres(#[case] json: &str) {
    let read = |json| {
        serde_json::from_str::<Metres>(json)
            .map(Metres::get)
            .map_err(|e| e.to_string())
    };
    let count = serde_json::from_str::<NonZeroU64>(json).map_err(|e| e.to_string());
    assert_eq!(read(json), count);
}

#[test]
fn beacon_interval_of_200_tu_is_204_8_ms() {
    let tu: TimeUnits = serde_json::from_str("200").expect("200 TU parses");
    assert_eq!(tu.as_duration(), Duration::from_micros(204_800));
    assert!(serde_json::from_str::<TimeUnits>("0").is_err());
}

proptest! {
    /// Every value with two decimals is exact in both directions.
    #[test]
    fn two_decimal_values_are_exact(hundredths in -2_000_000_000i32..=2_000_000_000) {
        let value = f64::from(hundredths) / 100.0;
        prop_assert_eq!(to_hundredths(value, Rounding::Down), hundredths);
        prop_assert_eq!(to_hundredths(value, Rounding::Up), hundredths);
    }

    /// Any other value lies between its two roundings, which are one hundredth apart.
    #[test]
    fn finer_values_are_bracketed(value in -1e7f64..1e7) {
        let (down, up) = (to_hundredths(value, Rounding::Down), to_hundredths(value, Rounding::Up));
        prop_assert!(up == down || Some(up) == down.checked_add(1), "{} → {}, {}", value, down, up);
        prop_assert!(f64::from(down) / 100.0 <= value, "{} ≥ {}", value, down);
        prop_assert!(value <= f64::from(up) / 100.0, "{} ≤ {}", value, up);
    }
}
