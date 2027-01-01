// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the quantities: ranges, units in text, interpolation, seconds and attenuations.

use proptest::prelude::*;
use rstest::rstest;
use serde::de::DeserializeOwned;

use super::*;

#[test]
fn quantities_without_a_unit_print_the_number_alone() {
    assert_eq!(PathLossExponent::constant(3.3).to_string(), "3.3");
    assert_eq!(Shadowing::constant(6.0).to_string(), "6 dB");
}

/// What `value`, a TOML value, reads as: the quantity in its unit, or the parser's message.
fn read<T: DeserializeOwned + fmt::Display>(value: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Field<T> {
        v: T,
    }
    toml::from_str::<Field<T>>(&format!("v = {value}"))
        .map(|field| field.v.to_string())
        .map_err(|e| e.message().to_owned())
}

#[rstest]
#[case::a_coordinate(read::<Meters>("-12.5"), Ok("-12.5 m"))]
#[case::a_coordinate_beyond_any(read::<Meters>("inf"), Err("inf is not a finite number of metres"))]
#[case::a_height(read::<Height>("1.5"), Ok("1.5 m"))]
#[case::a_height_below_ground(read::<Height>("-0.1"), Err("-0.1 is not a height of 0 m or more"))]
#[case::a_spacing(read::<Spacing>("80"), Ok("80 m"))]
#[case::no_spacing(read::<Spacing>("0.0"), Err("0 is not a spacing above 0 m"))]
#[case::a_speed(read::<Speed>("60"), Ok("60 km/h"))]
#[case::a_speed_not_a_number(read::<Speed>("nan"), Err("NaN is not a speed above 0 km/h"))]
#[case::a_distance(read::<Distance>("0.0"), Ok("0 m"))]
#[case::a_negative_distance(read::<Distance>("-1.0"), Err("-1 is not a distance of 0 m or more"))]
#[case::a_latitude(read::<Latitude>("-90"), Ok("-90 °"))]
#[case::beyond_a_pole(read::<Latitude>("90.5"), Err("90.5 is not a latitude of -90° to 90°"))]
#[case::a_longitude(read::<Longitude>("180"), Ok("180 °"))]
#[case::beyond_the_antimeridian(
    read::<Longitude>("-180.5"),
    Err("-180.5 is not a longitude of -180° to 180°")
)]
#[case::a_path_loss_exponent(read::<PathLossExponent>("3.3"), Ok("3.3"))]
#[case::no_path_loss(read::<PathLossExponent>("0.0"), Err("0 is not an exponent above 0"))]
#[case::no_shadowing(read::<Shadowing>("0.0"), Ok("0 dB"))]
#[case::a_shadowing_below_none(
    read::<Shadowing>("-inf"),
    Err("-inf is not a standard deviation of 0 dB or more")
)]
#[case::a_rate(read::<Rate>("1.5"), Ok("1.5 Mb/s"))]
#[case::no_rate(read::<Rate>("0.0"), Err("0 is not a rate above 0 Mb/s"))]
fn a_quantity_is_read_through_its_check_and_printed_in_its_unit(
    #[case] read: Result<String, String>,
    #[case] expected: Result<&str, &str>,
) {
    assert_eq!(read, expected.map(str::to_owned).map_err(str::to_owned));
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
#[case::a_fraction_below_0(1.0, 2.0, -1.0, 1.0)]
#[case::a_fraction_above_1(1.0, 2.0, 2.0, 2.0)]
#[case::a_fraction_that_is_not_a_number(1.0, 2.0, f64::NAN, 1.0)]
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

/// Airtimes of overlapping frames add up: a share above 100 % is one.
#[rstest]
#[case::none(0.0, true)]
#[case::the_whole_second(100.0, true)]
#[case::overlapping_frames(130.5, true)]
#[case::negative(-0.1, false)]
#[case::not_a_number(f64::NAN, false)]
#[case::infinite(f64::INFINITY, false)]
fn a_share_is_a_finite_percentage_of_0_or_more(#[case] pct: f64, #[case] valid: bool) {
    assert_eq!(
        Percent::try_from(pct).ok().map(Percent::get),
        valid.then_some(pct)
    );
}

#[rstest]
#[case::zero(0.0, true)]
#[case::the_largest(f64::MAX, true)]
#[case::the_smallest(f64::MIN, true)]
#[case::not_a_number(f64::NAN, false)]
#[case::infinite(f64::INFINITY, false)]
#[case::negative_infinity(f64::NEG_INFINITY, false)]
fn a_finite_number_is_any_but_infinity_and_nan(#[case] value: f64, #[case] valid: bool) {
    assert_eq!(
        Finite::try_from(value).ok().map(Finite::get),
        valid.then_some(value)
    );
}

#[test]
fn a_number_that_is_not_finite_is_refused_by_its_range() {
    assert_eq!(
        Finite::try_from(f64::INFINITY).map_err(|e| e.to_string()),
        Err("inf is not a finite number".to_owned())
    );
}

#[rstest]
#[case::none(0.0, true)]
#[case::half(0.5, true)]
#[case::all(1.0, true)]
#[case::below_none(-0.001, false)]
#[case::above_all(1.001, false)]
#[case::not_a_number(f64::NAN, false)]
#[case::infinite(f64::INFINITY, false)]
fn a_fraction_is_0_to_1(#[case] value: f64, #[case] valid: bool) {
    assert_eq!(
        Fraction::try_from(value).ok().map(Fraction::get),
        valid.then_some(value)
    );
}

#[test]
fn a_fraction_out_of_range_is_refused_by_its_range() {
    assert_eq!(
        Fraction::try_from(1.5).map_err(|e| e.to_string()),
        Err("1.5 is not a fraction of 0 to 1".to_owned())
    );
}

#[rstest]
#[case::none_of_three(0, 3, Some(0.0))]
#[case::two_of_three(2, 3, Some(2.0 / 3.0))]
#[case::all_of_one(1, 1, Some(1.0))]
#[case::more_than_the_whole(4, 3, None)]
fn a_fraction_of_counts_is_their_quotient_if_the_part_is_no_more_than_the_whole(
    #[case] part: usize,
    #[case] whole: usize,
    #[case] expected: Option<f64>,
) {
    let whole = NonZeroUsize::new(whole).expect("a whole");
    assert_eq!(Fraction::of(part, whole).map(Fraction::get), expected);
}

#[test]
fn a_share_below_0_is_refused_by_its_range() {
    assert_eq!(
        Percent::try_from(-0.1).map_err(|e| e.to_string()),
        Err("-0.1 is not a share of 0 % or more".to_owned())
    );
}

/// An interval's error keeps its two ends and shows them in their unit (a speed, a time), as the
/// scenario's author wrote them.
#[test]
fn an_interval_upside_down_is_refused_with_its_two_ends() {
    let speed = |kmh: f64| Speed::try_from(kmh).expect("a speed");
    assert_eq!(
        Interval::try_from([speed(60.0), speed(10.0)]).map_err(|e| e.to_string()),
        Err("an interval [low, high] needs low ≤ high, got [60 km/h, 10 km/h]".to_owned())
    );
    let seconds = |s: f64| Seconds::try_from(s).expect("seconds");
    assert_eq!(
        Interval::try_from([seconds(5.0), seconds(1.5)]).map_err(|e| e.to_string()),
        Err("an interval [low, high] needs low ≤ high, got [5 s, 1.5 s]".to_owned())
    );
}

#[rstest]
#[case::none(0, 10_000, 0.0)]
#[case::a_ten_thousandth(1, 10_000, 0.0001)]
#[case::over_the_whole(1_234_567, 10_000, 123.4567)]
#[case::the_most_units(u64::MAX, 1, 18_446_744_073_709_551_615.0)]
fn a_share_of_units_is_the_number_its_digits_say(
    #[case] units: u64,
    #[case] one: u64,
    #[case] pct: f64,
) {
    let one = NonZeroU64::new(one).expect("not 0");
    assert_eq!(Percent::of_units(units, one).get(), pct);
}

#[rstest]
#[case::zero(Duration::ZERO, None)]
#[case::a_nanosecond(Duration::from_nanos(1), Some(Duration::from_nanos(1)))]
#[case::ten_minutes(Duration::from_secs(600), Some(Duration::from_secs(600)))]
fn a_duration_is_positive_seconds_unless_it_is_zero(
    #[case] d: Duration,
    #[case] expected: Option<Duration>,
) {
    assert_eq!(
        PositiveSeconds::try_from(d).ok().map(PositiveSeconds::get),
        expected
    );
}

#[rstest]
#[case::whole_decibels(10.0, Some("10 dB"))]
#[case::the_least(0.01, Some("0.01 dB"))]
#[case::one_decimal(2.5, Some("2.5 dB"))]
#[case::a_finer_value(3.456, Some("3.45 dB"))]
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

impl Meters {
    /// A constant of a test; a value out of range fails the build.
    pub(crate) const fn constant(m: f64) -> Self {
        match Self::new(m) {
            Ok(value) => value,
            Err(error) => panic!("{}", error.quantity.into_str()),
        }
    }
}

/// A finite `f64` of either sign: normal, subnormal or zero, `-0.0` too. So two ends may be of
/// opposite signs, or `-f64::MAX` and `f64::MAX`.
fn finite_f64() -> impl Strategy<Value = f64> {
    use prop::num::f64::{NEGATIVE, NORMAL, POSITIVE, SUBNORMAL, ZERO};
    POSITIVE | NEGATIVE | NORMAL | SUBNORMAL | ZERO
}

/// Two finite ends: any two, or the same twice, or neighbours. Of equal ends, the sum of their
/// shares rounds past them for about 6% of the fractions within 0–1 (measured 2027-01-01), so a
/// missing clamp fails under any seed.
fn two_ends() -> impl Strategy<Value = (f64, f64)> {
    prop_oneof![
        (finite_f64(), finite_f64()),
        finite_f64().prop_map(|a| (a, a)),
        finite_f64().prop_map(|a| (a, a.next_up().min(f64::MAX))),
    ]
}

/// A fraction: any `f64`, NaN and the infinities included, or as often one within 0–1, where
/// `any` draws few but tiny ones.
fn any_fraction() -> impl Strategy<Value = f64> {
    prop_oneof![any::<f64>(), 0.0..=1.0_f64]
}

proptest! {
    #[test]
    fn a_value_between_two_finite_ends_is_finite_and_between_them_for_any_fraction(
        (a, b) in two_ends(),
        fraction in any_fraction(),
    ) {
        let value = lerp(a, b, fraction);
        prop_assert!(value.is_finite(), "{}", value);
        prop_assert!(a.min(b) <= value && value <= a.max(b), "{} from {} to {}", value, a, b);
    }

    #[test]
    #[expect(
        clippy::float_cmp,
        reason = "the end itself: 0 of the way is a · 1 + b · 0, exactly a (a sign of 0 aside)"
    )]
    fn a_value_none_or_all_of_the_way_is_an_end((a, b) in two_ends()) {
        prop_assert_eq!(lerp(a, b, 0.0), a);
        prop_assert_eq!(lerp(a, b, 1.0), b);
    }
}
