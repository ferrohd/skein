// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the quantities: ranges, units in text, interpolation, seconds and attenuations.

use super::*;

#[test]
fn quantities_without_a_unit_print_the_number_alone() {
    assert_eq!(PathLossExponent::constant(3.3).to_string(), "3.3");
    assert_eq!(Shadowing::constant(6.0).to_string(), "6 dB");
}

#[test]
fn quantities_reject_non_finite_values_and_values_out_of_range() {
    for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(Meters::try_from(v).is_err(), "{v}");
    }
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
    for (lat, valid) in [(-90.0, true), (90.0, true), (41.9, true), (90.1, false)] {
        assert_eq!(Latitude::try_from(lat).is_ok(), valid, "{lat}");
    }
    for (lon, valid) in [(-180.0, true), (180.0, true), (12.5, true), (-180.1, false)] {
        assert_eq!(Longitude::try_from(lon).is_ok(), valid, "{lon}");
    }
}

#[test]
fn a_value_between_two_ends_stays_between_them() {
    let m = |v: f64| Meters::try_from(v).expect("finite");
    for (a, b, f, expected) in [
        (0.0, 10.0, 0.25, 2.5),
        (10.0, 0.0, 0.25, 7.5),
        (-5.0, 5.0, 0.5, 0.0),
        (1.0, 2.0, -1.0, 1.0),
        (1.0, 2.0, 2.0, 2.0),
        (1.0, 2.0, f64::NAN, 1.0),
        (-f64::MAX, f64::MAX, 1.0, f64::MAX),
    ] {
        assert_eq!(m(a).lerp(m(b), f).get(), expected, "{a} to {b} at {f}");
    }
    let h = |v: f64| Height::try_from(v).expect("not negative");
    assert_eq!(h(0.0).lerp(h(120.0), 0.5).get(), 60.0);
}

#[test]
fn seconds_are_finite_and_not_negative_and_positive_seconds_not_zero() {
    assert_eq!(
        Seconds::try_from(0.0).map(Duration::from),
        Ok(Duration::ZERO)
    );
    assert_eq!(
        Seconds::try_from(2.5).map(Duration::from),
        Ok(Duration::from_millis(2500))
    );
    for s in [-1.0, f64::NAN, f64::INFINITY, 1e300] {
        assert!(Seconds::try_from(s).is_err(), "{s}");
    }
    assert!(PositiveSeconds::try_from(0.0).is_err());
    assert!(PositiveSeconds::try_from(600.0).is_ok());
}

#[test]
fn an_attenuation_is_above_0_db_to_the_hundredth() {
    for (db, shown) in [
        (10.0, Some("10 dB")),
        (0.01, Some("0.01 dB")),
        (2.5, Some("2.5 dB")),
        (3.456, Some("3.45 dB")),
        (0.009, None),
        (0.0, None),
        (-3.0, None),
        (f64::NAN, None),
        (f64::INFINITY, None),
    ] {
        assert_eq!(
            Attenuation::try_from(db)
                .ok()
                .map(|a| a.to_string())
                .as_deref(),
            shown,
            "{db}"
        );
    }
}
