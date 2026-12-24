// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the TX power formula: the worked examples of 05 §2.3, tables per profile and band with
//! hand-computed results (limits from the Nix profile data, `etsi` and the L5 reference profiles,
//! kept current by `checks.rust-fixtures`), A16, and properties of the result.
#![expect(
    clippy::arithmetic_side_effects,
    reason = "the properties recompute the formula with plain i32 arithmetic on bounded inputs, \
              independently of the unit types; an overflow would fail the test"
)]

use std::collections::BTreeMap;

use proptest::prelude::*;
use serde::Deserialize;
use strum::VariantArray;

use super::*;
use crate::fixtures::POWER_LIMITS_JSON;
use crate::name::assert_text_forms;

/// `bands.<band>` of a profile, power fields only.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BandData {
    max_eirp_dbm: Option<Dbm>,
    max_conducted_dbm: Option<Dbm>,
}

fn limits_of(profile: &str, band: &str) -> PowerLimits {
    let all: BTreeMap<String, BTreeMap<String, BandData>> =
        serde_json::from_str(POWER_LIMITS_JSON).expect("fixture is JSON");
    let data = &all[profile][band];
    PowerLimits::new(
        data.max_eirp_dbm.map(MaxEirp),
        data.max_conducted_dbm.map(MaxConducted),
    )
}

fn dbm(value: f64) -> Dbm {
    Dbm::try_from(value).expect("finite")
}

fn dbi(value: f64) -> Dbi {
    Dbi::try_from(value).expect("finite")
}

fn db(value: f64) -> Db {
    Db::try_from(value).expect("finite")
}

/// Antenna data with this gain (dBi) and feed loss (dB), which pass A6.
fn antenna(gain: f64, loss: f64) -> Antenna {
    Antenna::new(dbi(gain), db(loss)).expect("passes A6")
}

/// Antenna data with this gain and feed loss in hundredths of a dB, which pass A6.
fn antenna_hundredths(gain: i32, loss: i32) -> Antenna {
    Antenna::new(Dbi::from_hundredths(gain), Db::from_hundredths(loss)).expect("passes A6")
}

/// The formula for a band: (level in dBm, limiting term, EIRP estimate in hundredths of a dBm).
fn tx(
    limits: PowerLimits,
    gain: f64,
    loss: f64,
    request: Option<f64>,
    card_dbm: u8,
) -> Result<(u8, Limit, i32), BelowMinimum> {
    let ceiling = ceiling(limits, antenna(gain, loss), request.map(dbm))?;
    let power = ceiling.with_card_max(TxLevel::from_dbm(card_dbm));
    Ok((
        power.level().dbm(),
        power.limit(),
        power.eirp_estimate().hundredths(),
    ))
}

#[test]
fn the_worked_examples_of_05_section_2_3() {
    let (mesh24, mesh5) = (limits_of("etsi", "mesh24"), limits_of("etsi", "mesh5"));
    // mesh24, 5 dBi, 0 dB, no request: 20 − 5 + 0 = 15 dBm, EIRP 20 dBm.
    assert_eq!(
        tx(mesh24, 5.0, 0.0, None, 23),
        Ok((15, Limit::MaxEirp, 2000))
    );
    // mesh5, same antenna: 27 − 5 + 0 = 22 dBm.
    assert_eq!(
        tx(mesh5, 5.0, 0.0, None, 25),
        Ok((22, Limit::MaxEirp, 2700))
    );
    // A declared 5 dB feed loss counts as 3 dB: 20 − 5 + 3 = 18 dBm.
    let capped = ceiling(mesh24, antenna(5.0, 5.0), None).expect("settable");
    assert_eq!(capped.feed_loss(), FEED_LOSS_CAP);
    assert_eq!(
        capped.with_card_max(TxLevel::from_dbm(23)).level(),
        TxLevel::from_dbm(18)
    );
}

/// A table row: case, profile, band, gain dBi, feed loss dB, request dBm, card max dBm, expected
/// (level dBm, limiting term, EIRP estimate in hundredths of a dBm).
type Row = (
    &'static str,
    &'static str,
    &'static str,
    f64,
    f64,
    Option<f64>,
    u8,
    (u8, Limit, i32),
);

#[test]
#[expect(clippy::too_many_lines, reason = "one table with a row per case")]
fn every_profile_and_band_gives_the_hand_computed_power() {
    use Limit::{CardMax, MaxConducted, MaxEirp, Requested};
    let rows: [Row; 22] = [
        (
            "decimals that floats get wrong: 20 − 2.24 + 0.24 = 18",
            "etsi",
            "mesh24",
            2.24,
            0.24,
            None,
            23,
            (18, MaxEirp, 2000),
        ),
        (
            "fractional ceiling rounds down: 20 − 5.5 = 14.5",
            "etsi",
            "mesh24",
            5.5,
            0.0,
            None,
            23,
            (14, MaxEirp, 1950),
        ),
        (
            "request below the limit",
            "etsi",
            "mesh24",
            5.0,
            0.0,
            Some(12.0),
            23,
            (12, Requested, 1700),
        ),
        (
            "request above the limit",
            "etsi",
            "mesh24",
            5.0,
            0.0,
            Some(30.0),
            23,
            (15, MaxEirp, 2000),
        ),
        (
            "request equal to the limit reports the limit",
            "etsi",
            "mesh24",
            5.0,
            0.0,
            Some(15.0),
            23,
            (15, MaxEirp, 2000),
        ),
        (
            "fractional request rounds down",
            "etsi",
            "mesh24",
            5.0,
            0.0,
            Some(12.9),
            23,
            (12, Requested, 1700),
        ),
        (
            "weak card",
            "etsi",
            "mesh24",
            5.0,
            0.0,
            None,
            14,
            (14, CardMax, 1900),
        ),
        (
            "card equal to the limit reports the limit",
            "etsi",
            "mesh24",
            5.0,
            0.0,
            None,
            15,
            (15, MaxEirp, 2000),
        ),
        (
            "card equal to the request reports the card",
            "etsi",
            "mesh24",
            5.0,
            0.0,
            Some(14.0),
            14,
            (14, CardMax, 1900),
        ),
        (
            "card below a fractional ceiling: 14 < 14.5",
            "etsi",
            "mesh24",
            5.5,
            0.0,
            None,
            14,
            (14, CardMax, 1950),
        ),
        (
            "EIRP term below a request after rounding: 7.5 < 7.9",
            "etsi",
            "mesh24",
            12.5,
            0.0,
            Some(7.9),
            23,
            (7, MaxEirp, 1950),
        ),
        (
            "gain equal to the EIRP limit: 0 dBm",
            "etsi",
            "mesh24",
            20.0,
            0.0,
            None,
            23,
            (0, MaxEirp, 2000),
        ),
        (
            "feed loss above 3 dB counts as 3 dB; EIRP estimated with 3 dB",
            "etsi",
            "mesh24",
            5.0,
            5.0,
            None,
            23,
            (18, MaxEirp, 2000),
        ),
        (
            "mesh5 decimals: 27 − 4.9 + 0.9 = 23",
            "etsi",
            "mesh5",
            4.9,
            0.9,
            None,
            25,
            (23, MaxEirp, 2700),
        ),
        (
            "mesh5 at the minimum: 27 − 27.5 + 0.5 = 0",
            "etsi",
            "mesh5",
            27.5,
            0.5,
            None,
            25,
            (0, MaxEirp, 2700),
        ),
        (
            "fcc: conducted cap below the EIRP term (2 dBi)",
            "fcc",
            "mesh24",
            2.0,
            0.0,
            None,
            30,
            (30, MaxConducted, 3200),
        ),
        (
            "fcc: 6 dBi ties conducted and EIRP, the EIRP term is reported",
            "fcc",
            "mesh5",
            6.0,
            0.0,
            None,
            30,
            (30, MaxEirp, 3600),
        ),
        (
            "fcc: the 6 dBi rule, 9 dBi → 27 dBm (05 §6.1)",
            "fcc",
            "mesh5",
            9.0,
            0.0,
            None,
            30,
            (27, MaxEirp, 3600),
        ),
        (
            "fcc: weak card",
            "fcc",
            "mesh24",
            2.0,
            0.0,
            None,
            25,
            (25, CardMax, 2700),
        ),
        (
            "ham-us mesh24 follows fcc",
            "ham-us",
            "mesh24",
            9.0,
            0.0,
            None,
            30,
            (27, MaxEirp, 3600),
        ),
        (
            "ham-us mesh5 has no limits: card max",
            "ham-us",
            "mesh5",
            5.0,
            0.0,
            None,
            24,
            (24, CardMax, 2900),
        ),
        (
            "ham-us mesh5 with a request (minimum power necessary)",
            "ham-us",
            "mesh5",
            5.0,
            0.0,
            Some(10.0),
            24,
            (10, Requested, 1500),
        ),
    ];
    for (what, profile, band, gain, loss, request, card, expected) in rows {
        let got = tx(limits_of(profile, band), gain, loss, request, card);
        assert_eq!(got, Ok(expected), "{profile} {band}: {what}");
    }
}

#[test]
fn a_ceiling_below_0_dbm_is_a16() {
    let mesh24 = limits_of("etsi", "mesh24");
    for (what, limits, gain, loss, request, power, limit) in [
        (
            "gain above the EIRP limit",
            mesh24,
            20.01,
            0.0,
            None,
            -1,
            Limit::MaxEirp,
        ),
        (
            "feed loss above 3 dB does not rescue it",
            mesh24,
            24.0,
            5.0,
            None,
            -100,
            Limit::MaxEirp,
        ),
        (
            "negative request",
            mesh24,
            5.0,
            0.0,
            Some(-1.0),
            -100,
            Limit::Requested,
        ),
        (
            "slightly negative request",
            mesh24,
            5.0,
            0.0,
            Some(-0.01),
            -1,
            Limit::Requested,
        ),
        (
            "tie below zero reports the limit",
            mesh24,
            21.0,
            0.0,
            Some(-1.0),
            -100,
            Limit::MaxEirp,
        ),
        (
            "negative request without any profile limit",
            limits_of("ham-us", "mesh5"),
            5.0,
            0.0,
            Some(-3.0),
            -300,
            Limit::Requested,
        ),
        (
            "negative conducted cap",
            PowerLimits::new(None, Some(MaxConducted(Dbm::from_whole(-1)))),
            0.0,
            0.0,
            None,
            -100,
            Limit::MaxConducted,
        ),
    ] {
        let term = ceiling(limits, antenna(gain, loss), request.map(dbm))
            .expect_err(what)
            .term();
        assert_eq!(
            (term.power().hundredths(), term.limit()),
            (power, limit),
            "{what}"
        );
    }
}

#[test]
fn a6_accepts_zero_and_names_each_negative_value() {
    use AntennaFault::{NegativeFeedLoss, NegativeGain, NegativeGainAndFeedLoss};
    for (what, gain, loss, expected) in [
        ("zero gain and feed loss", 0.0, 0.0, Ok(())),
        (
            "feed loss above 3 dB is kept, not refused",
            5.0,
            4.5,
            Ok(()),
        ),
        ("slightly negative gain", -0.01, 0.0, Err(NegativeGain)),
        (
            "slightly negative feed loss",
            5.0,
            -0.01,
            Err(NegativeFeedLoss),
        ),
        ("both negative", -1.0, -1.0, Err(NegativeGainAndFeedLoss)),
    ] {
        let result = Antenna::new(dbi(gain), db(loss));
        assert_eq!(result.map(|_| ()), expected, "{what}");
        if let Ok(antenna) = result {
            assert_eq!(
                (antenna.gain(), antenna.feed_loss()),
                (dbi(gain), db(loss)),
                "{what}: kept as declared"
            );
        }
    }
}

#[test]
fn power_limits_keep_each_limit_in_its_place() {
    let limits = PowerLimits::new(Some(MaxEirp(dbm(20.0))), Some(MaxConducted(dbm(30.0))));
    assert_eq!(
        (limits.max_eirp(), limits.max_conducted()),
        (Some(dbm(20.0)), Some(dbm(30.0)))
    );
    let none = PowerLimits::new(None, None);
    assert_eq!((none.max_eirp(), none.max_conducted()), (None, None));
}

#[test]
fn the_ceiling_reports_its_bound_before_the_card_is_known() {
    let etsi = ceiling(limits_of("etsi", "mesh24"), antenna(5.5, 1.0), None).expect("settable");
    let bound = etsi.bound().expect("etsi has an EIRP limit");
    assert_eq!((bound.power(), bound.limit()), (dbm(15.5), Limit::MaxEirp));
    assert_eq!(etsi.gain(), dbi(5.5));
    let open = ceiling(limits_of("ham-us", "mesh5"), antenna(5.0, 0.0), None).expect("settable");
    assert_eq!(open.bound(), None);
}

#[test]
fn without_the_card_the_other_terms_set_the_power_or_none_does() {
    let etsi = ceiling(limits_of("etsi", "mesh24"), antenna(5.5, 1.0), None).expect("settable");
    let power = etsi.without_card_max().expect("etsi has an EIRP limit");
    // 20 − 5.5 + 1 = 15.5 dBm, rounded down; the EIRP estimate is 15 + 5.5 − 1.
    assert_eq!(
        (power.level(), power.limit(), power.eirp_estimate()),
        (TxLevel::from_dbm(15), Limit::MaxEirp, dbm(19.5))
    );
    let requested = ceiling(
        limits_of("etsi", "mesh24"),
        antenna(2.0, 0.0),
        Some(dbm(10.7)),
    )
    .expect("settable");
    assert_eq!(
        requested.without_card_max().map(|p| (p.level(), p.limit())),
        Some((TxLevel::from_dbm(10), Limit::Requested))
    );
    let open = ceiling(limits_of("ham-us", "mesh5"), antenna(5.0, 0.0), None).expect("settable");
    assert_eq!(
        open.without_card_max(),
        None,
        "only the card would limit it"
    );
}

#[test]
fn tx_levels_are_whole_non_negative_dbm() {
    for (mbm, dbm) in [
        (0, 0),
        (99, 0),
        (2399, 23),
        (2400, 24),
        (25_500, 255),
        (u32::MAX, 255),
    ] {
        assert_eq!(TxLevel::from_mbm_floor(mbm).dbm(), dbm, "{mbm} mBm");
    }
    let level = TxLevel::from_dbm(22);
    assert_eq!(level.mbm(), 2200);
    assert_eq!(level.power(), Dbm::from_whole(22));
    assert_eq!(level.to_string(), "22 dBm");
}

/// Position of each variant in `VARIANTS`; the exhaustive match stops compiling when one is added.
fn limit_index(limit: Limit) -> usize {
    match limit {
        Limit::MaxEirp => 0,
        Limit::MaxConducted => 1,
        Limit::CardMax => 2,
        Limit::Requested => 3,
    }
}

#[test]
fn limit_names_round_trip_and_all_is_the_tie_order() {
    for (i, &limit) in Limit::VARIANTS.iter().enumerate() {
        assert_eq!(limit_index(limit), i, "Limit::VARIANTS order");
    }
    assert_text_forms::<Limit>(&["max-eirp", "max-conducted", "card-max", "requested"]);
    assert!(
        Limit::VARIANTS.is_sorted(),
        "the derived order is the tie order"
    );
    assert!("eirp".parse::<Limit>().is_err());
}

/// Hundredths of a dB, as test inputs.
fn hundredths(range: std::ops::RangeInclusive<i32>) -> impl Strategy<Value = i32> {
    range
}

proptest! {
    /// The result meets every term, is the highest whole dBm that does, and names the smallest term
    /// (ties by `Limit` order); the EIRP estimate never exceeds the limit.
    #[test]
    fn the_level_is_the_highest_whole_dbm_within_every_term(
        max_eirp in proptest::option::of(hundredths(0..=4000)),
        max_conducted in proptest::option::of(hundredths(0..=4000)),
        gain in hundredths(0..=3000),
        loss in hundredths(0..=600),
        request in proptest::option::of(hundredths(-500..=4000)),
        card in 0u8..=40,
    ) {
        let limits = PowerLimits::new(
            max_eirp.map(|e| MaxEirp(Dbm::from_hundredths(e))),
            max_conducted.map(|c| MaxConducted(Dbm::from_hundredths(c))),
        );
        let counted_loss = loss.min(300);
        let eirp_term = max_eirp.map(|e| e - gain + counted_loss);
        let terms: Vec<(i32, Limit)> = [
            eirp_term.map(|t| (t, Limit::MaxEirp)),
            max_conducted.map(|t| (t, Limit::MaxConducted)),
            request.map(|t| (t, Limit::Requested)),
        ].into_iter().flatten().collect();
        let result = ceiling(limits, antenna_hundredths(gain, loss), request.map(Dbm::from_hundredths));
        let smallest = terms.iter().min_by_key(|(power, limit)| (*power, *limit)).copied();
        match (result, smallest) {
            (Err(below), Some((power, limit))) => {
                prop_assert!(power < 0);
                prop_assert_eq!((below.term().power().hundredths(), below.term().limit()), (power, limit));
            }
            (Err(below), None) => prop_assert!(false, "{:?} without terms", below),
            (Ok(ceiling), smallest) => {
                prop_assert!(smallest.is_none_or(|(power, _)| power >= 0));
                // Without the card, the same terms but the card's decide.
                let alone = ceiling.without_card_max();
                prop_assert_eq!(alone.is_some(), !terms.is_empty());
                if let Some(alone) = alone {
                    let other = terms.iter().min_by_key(|(t, l)| (*t, *l)).copied().expect("a term");
                    // The highest whole dBm within it; mac80211's levels end at 255 dBm.
                    prop_assert_eq!(i32::from(alone.level().dbm()), other.0.min(25_500) / 100);
                    prop_assert_eq!(alone.limit(), other.1);
                }
                let power = ceiling.with_card_max(TxLevel::from_dbm(card));
                let level = i32::from(power.level().dbm()) * 100;
                let card_term = (i32::from(card) * 100, Limit::CardMax);
                let all: Vec<(i32, Limit)> = terms.iter().copied().chain([card_term]).collect();
                prop_assert!(all.iter().all(|(t, _)| level <= *t), "level {} within {:?}", level, all);
                prop_assert!(all.iter().any(|(t, _)| level + 100 > *t), "level {} is the highest in {:?}", level, all);
                let binding = all.iter().min_by_key(|(t, l)| (*t, *l)).copied().expect("card term");
                prop_assert_eq!(power.limit(), binding.1);
                prop_assert_eq!(power.eirp_estimate().hundredths(), level + gain - counted_loss);
                if let Some(e) = max_eirp {
                    prop_assert!(power.eirp_estimate().hundredths() <= e, "EIRP within the limit");
                }
            }
        }
    }

    /// More antenna gain never raises the power; feed loss above 3 dB changes nothing.
    #[test]
    fn more_gain_never_raises_power_and_loss_stops_at_3_db(
        gain in hundredths(0..=2500),
        extra_gain in hundredths(0..=500),
        loss in hundredths(300..=1000),
    ) {
        let limits = limits_of("etsi", "mesh5");
        let level = |gain: i32, loss: i32| {
            ceiling(limits, antenna_hundredths(gain, loss), None)
                .map(|c| c.with_card_max(TxLevel::from_dbm(40)).level())
        };
        match (level(gain, 0), level(gain + extra_gain, 0)) {
            (Ok(low_gain), Ok(high_gain)) => prop_assert!(high_gain <= low_gain),
            (Ok(_) | Err(_), Err(_)) => {}
            (Err(_), Ok(_)) => prop_assert!(false, "more gain made the band settable"),
        }
        prop_assert_eq!(level(gain, loss), level(gain, 300));
    }
}
