// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the quantities: ranges, units in text, interpolation, seconds and attenuations.

use rstest::rstest;

use super::*;

#[test]
fn quantities_without_a_unit_print_the_number_alone() {
    assert_eq!(PathLossExponent::constant(3.3).to_string(), "3.3");
    assert_eq!(Shadowing::constant(6.0).to_string(), "6 dB");
}

#[rstest]
#[case::not_a_number(f64::NAN)]
#[case::infinity(f64::INFINITY)]
#[case::negative_infinity(f64::NEG_INFINITY)]
fn quantities_reject_non_finite_values(#[case] v: f64) {
    assert!(Meters::try_from(v).is_err());
}

#[test]
fn quantities_reject_values_out_of_range() {
    assert!(Meters::try_from(-12.5).is_ok());
    assert!(Height::try_from(0.0).is_ok());
    assert!(Height::try_from(-0.1).is_err());
    assert!(Spacing::try_from(0.0).is_err());
    assert!(Speed::try_from(0.0).is_err());
    assert!(PathLossExponent::try_from(0.0).is_err());
    assert!(Shadowing::try_from(0.0).is_ok());
    assert!(Shadowing::try_from(-1.0).is_err());
    assert!(Distance::try_from(0.0).is_ok());
    assert!(Distance::try_from(-0.1).is_err());
}

#[rstest]
#[case::the_south_pole(-90.0, true)]
#[case::the_north_pole(90.0, true)]
#[case::rome(41.9, true)]
#[case::beyond_a_pole(90.1, false)]
fn a_latitude_is_minus_90_to_90(#[case] lat: f64, #[case] valid: bool) {
    assert_eq!(Latitude::try_from(lat).is_ok(), valid);
}

#[rstest]
#[case::the_antimeridian_from_the_west(-180.0, true)]
#[case::the_antimeridian_from_the_east(180.0, true)]
#[case::rome(12.5, true)]
#[case::beyond_the_antimeridian(-180.1, false)]
fn a_longitude_is_minus_180_to_180(#[case] lon: f64, #[case] valid: bool) {
    assert_eq!(Longitude::try_from(lon).is_ok(), valid);
}

#[rstest]
#[case::a_quarter_of_the_way_up(0.0, 10.0, 0.25, 2.5)]
#[case::a_quarter_of_the_way_down(10.0, 0.0, 0.25, 7.5)]
#[case::halfway_across_zero(-5.0, 5.0, 0.5, 0.0)]
#[case::a_fraction_below_0_is_the_start(1.0, 2.0, -1.0, 1.0)]
#[case::a_fraction_above_1_is_the_end(1.0, 2.0, 2.0, 2.0)]
#[case::a_fraction_that_is_not_a_number_is_the_start(1.0, 2.0, f64::NAN, 1.0)]
#[case::the_end_of_the_widest_span(-f64::MAX, f64::MAX, 1.0, f64::MAX)]
fn a_value_between_two_ends_stays_between_them(
    #[case] a: f64,
    #[case] b: f64,
    #[case] f: f64,
    #[case] expected: f64,
) {
    let m = |v: f64| Meters::try_from(v).expect("finite");
    assert_eq!(m(a).lerp(m(b), f).get(), expected);
}

#[test]
fn a_height_between_two_ends_stays_between_them() {
    let h = |v: f64| Height::try_from(v).expect("not negative");
    assert_eq!(h(0.0).lerp(h(120.0), 0.5).get(), 60.0);
}

#[test]
fn seconds_are_a_duration_from_zero() {
    assert_eq!(
        Seconds::try_from(0.0).map(Duration::from),
        Ok(Duration::ZERO)
    );
    assert_eq!(
        Seconds::try_from(2.5).map(Duration::from),
        Ok(Duration::from_millis(2500))
    );
}

#[rstest]
#[case::negative(-1.0)]
#[case::not_a_number(f64::NAN)]
#[case::infinity(f64::INFINITY)]
#[case::too_long_for_a_duration(1e300)]
fn seconds_are_finite_and_not_negative(#[case] s: f64) {
    assert!(Seconds::try_from(s).is_err());
}

#[test]
fn positive_seconds_are_not_zero() {
    assert!(PositiveSeconds::try_from(0.0).is_err());
    assert!(PositiveSeconds::try_from(600.0).is_ok());
}

#[rstest]
#[case::whole_decibels(10.0, Some("10 dB"))]
#[case::the_least(0.01, Some("0.01 dB"))]
#[case::one_decimal(2.5, Some("2.5 dB"))]
#[case::a_finer_value_rounds_down(3.456, Some("3.45 dB"))]
#[case::below_a_hundredth(0.009, None)]
#[case::zero(0.0, None)]
#[case::negative(-3.0, None)]
#[case::not_a_number(f64::NAN, None)]
#[case::infinity(f64::INFINITY, None)]
fn an_attenuation_is_above_0_db_to_the_hundredth(#[case] db: f64, #[case] shown: Option<&str>) {
    assert_eq!(
        Attenuation::try_from(db)
            .ok()
            .map(|a| a.to_string())
            .as_deref(),
        shown
    );
}
