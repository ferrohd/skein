// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use proptest::prelude::*;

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

#[test]
fn non_finite_values_are_rejected_by_every_unit() {
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(Dbm::try_from(value).is_err(), "dBm {value}");
        assert!(Dbi::try_from(value).is_err(), "dBi {value}");
        assert!(Db::try_from(value).is_err(), "dB {value}");
    }
}

#[test]
fn negative_gain_and_loss_are_values_not_type_errors() {
    assert_eq!(dbi(-1.0), -100);
    assert_eq!(db(-0.5), -50);
}

#[test]
fn decimals_as_written_are_exact() {
    // Text as in node.toml; several of these are not exact in binary (2.24 parses below 2.24).
    for (text, hundredths) in [
        ("4.9", 490),
        ("2.15", 215),
        ("2.24", 224),
        ("0.24", 24),
        ("0.1", 10),
        ("27", 2700),
        ("-0.05", -5),
        ("-80", -8000),
        ("1e-2", 1),
        ("20.10", 2010),
    ] {
        let value: f64 = text.parse().expect("a number");
        for (unit, got) in [("dBm", dbm(value)), ("dBi", dbi(value)), ("dB", db(value))] {
            assert_eq!(got, hundredths, "{text} {unit}");
        }
    }
}

#[test]
fn finer_values_round_to_the_side_of_less_tx_power() {
    for (value, dbm_hundredths, dbi_hundredths, db_hundredths) in [
        (5.001, 500, 501, 500),
        (5.009, 500, 501, 500),
        (0.125, 12, 13, 12),
        (-0.001, -1, 0, -1),
        (-2.155, -216, -215, -216),
        (5e-324, 0, 1, 0),
        (-5e-324, -1, 0, -1),
    ] {
        assert_eq!(dbm(value), dbm_hundredths, "{value} dBm rounds down");
        assert_eq!(dbi(value), dbi_hundredths, "{value} dBi rounds up");
        assert_eq!(db(value), db_hundredths, "{value} dB rounds down");
    }
}

#[test]
fn out_of_range_values_saturate() {
    for (value, expected) in [
        (1e300, i32::MAX),
        (f64::MAX, i32::MAX),
        (-1e300, i32::MIN),
        (21_474_836.48, i32::MAX),
        (21_474_836.469_9, i32::MAX - 1),
        (-21_474_836.48, i32::MIN),
        (-21_474_836.469_9, i32::MIN + 1),
    ] {
        assert_eq!(db(value), expected, "{value}");
    }
}

#[test]
fn display_shows_the_exact_value() {
    for (hundredths, text) in [
        (1750, "17.5 dBm"),
        (1800, "18 dBm"),
        (215, "2.15 dBm"),
        (-50, "-0.5 dBm"),
        (-5, "-0.05 dBm"),
        (0, "0 dBm"),
        (i32::MIN, "-21474836.48 dBm"),
    ] {
        assert_eq!(Dbm::from_hundredths(hundredths).to_string(), text);
    }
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
