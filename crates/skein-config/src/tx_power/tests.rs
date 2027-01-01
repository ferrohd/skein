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
use rstest::rstest;
use serde::Deserialize;
use skein_common::radio::ProfileName;
use skein_common::testing::assert_text_forms;
use skein_profiles::ShippedProfiles;
use skein_profiles::fixtures::{POWER_LIMITS_JSON, PROFILES_JSON};
use skein_profiles::testing::{TestLimits, power_limits};
use strum::VariantArray;

// The tables take the L5 reference profiles' limits too, which no image ships, so they run the
// formula within bare power limits; `a_shipped_profiles_band_limits_give_the_same_ceiling` ties
// that to the public `ceiling`.
use super::{ceiling_within as ceiling, *};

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
    power_limits(TestLimits {
        max_eirp: data.max_eirp_dbm,
        max_conducted: data.max_conducted_dbm,
    })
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
    assert_eq!(capped.feed_loss().get(), FEED_LOSS_CAP);
    assert_eq!(
        capped.with_card_max(TxLevel::from_dbm(23)).level(),
        TxLevel::from_dbm(18)
    );
}

#[rstest]
// 20 − 2.24 + 0.24 = 18
#[case::decimals_that_floats_get_wrong(
    "etsi", "mesh24", 2.24, 0.24, None, 23, (18, Limit::MaxEirp, 2000)
)]
// 20 − 5.5 = 14.5
#[case::a_fractional_ceiling_rounds_down(
    "etsi", "mesh24", 5.5, 0.0, None, 23, (14, Limit::MaxEirp, 1950)
)]
#[case::a_request_below_the_limit(
    "etsi", "mesh24", 5.0, 0.0, Some(12.0), 23, (12, Limit::Requested, 1700)
)]
#[case::a_request_above_the_limit(
    "etsi", "mesh24", 5.0, 0.0, Some(30.0), 23, (15, Limit::MaxEirp, 2000)
)]
#[case::a_request_equal_to_the_limit_reports_the_limit(
    "etsi", "mesh24", 5.0, 0.0, Some(15.0), 23, (15, Limit::MaxEirp, 2000)
)]
#[case::a_fractional_request_rounds_down(
    "etsi", "mesh24", 5.0, 0.0, Some(12.9), 23, (12, Limit::Requested, 1700)
)]
#[case::a_weak_card(
    "etsi", "mesh24", 5.0, 0.0, None, 14, (14, Limit::CardMax, 1900)
)]
#[case::a_card_equal_to_the_limit_reports_the_limit(
    "etsi", "mesh24", 5.0, 0.0, None, 15, (15, Limit::MaxEirp, 2000)
)]
#[case::a_card_equal_to_the_request_reports_the_card(
    "etsi", "mesh24", 5.0, 0.0, Some(14.0), 14, (14, Limit::CardMax, 1900)
)]
// 14 < 14.5
#[case::a_card_below_a_fractional_ceiling(
    "etsi", "mesh24", 5.5, 0.0, None, 14, (14, Limit::CardMax, 1950)
)]
// 7.5 < 7.9
#[case::the_eirp_term_below_a_request_after_rounding(
    "etsi", "mesh24", 12.5, 0.0, Some(7.9), 23, (7, Limit::MaxEirp, 1950)
)]
#[case::a_gain_equal_to_the_eirp_limit_gives_0_dbm(
    "etsi", "mesh24", 20.0, 0.0, None, 23, (0, Limit::MaxEirp, 2000)
)]
// The EIRP is estimated with 3 dB too.
#[case::a_feed_loss_above_3_db_counts_as_3_db(
    "etsi", "mesh24", 5.0, 5.0, None, 23, (18, Limit::MaxEirp, 2000)
)]
// 27 − 4.9 + 0.9 = 23
#[case::mesh5_decimals(
    "etsi", "mesh5", 4.9, 0.9, None, 25, (23, Limit::MaxEirp, 2700)
)]
// 27 − 27.5 + 0.5 = 0
#[case::mesh5_at_the_minimum(
    "etsi", "mesh5", 27.5, 0.5, None, 25, (0, Limit::MaxEirp, 2700)
)]
// 2 dBi
#[case::fcc_a_conducted_cap_below_the_eirp_term(
    "fcc", "mesh24", 2.0, 0.0, None, 30, (30, Limit::MaxConducted, 3200)
)]
#[case::fcc_6_dbi_ties_conducted_and_eirp_and_the_eirp_term_is_reported(
    "fcc", "mesh5", 6.0, 0.0, None, 30, (30, Limit::MaxEirp, 3600)
)]
// 9 dBi → 27 dBm (05 §6.1)
#[case::fcc_the_6_dbi_rule(
    "fcc", "mesh5", 9.0, 0.0, None, 30, (27, Limit::MaxEirp, 3600)
)]
#[case::fcc_a_weak_card(
    "fcc", "mesh24", 2.0, 0.0, None, 25, (25, Limit::CardMax, 2700)
)]
#[case::ham_us_mesh24_follows_fcc(
    "ham-us", "mesh24", 9.0, 0.0, None, 30, (27, Limit::MaxEirp, 3600)
)]
#[case::ham_us_mesh5_has_no_limits_so_the_card_max_sets_it(
    "ham-us", "mesh5", 5.0, 0.0, None, 24, (24, Limit::CardMax, 2900)
)]
// The minimum power necessary.
#[case::ham_us_mesh5_with_a_request(
    "ham-us", "mesh5", 5.0, 0.0, Some(10.0), 24, (10, Limit::Requested, 1500)
)]
fn every_profile_and_band_gives_the_hand_computed_power(
    #[case] profile: &str,
    #[case] band: &str,
    #[case] gain: f64,
    #[case] loss: f64,
    #[case] request: Option<f64>,
    #[case] card: u8,
    #[case] expected: (u8, Limit, i32),
) {
    let got = tx(limits_of(profile, band), gain, loss, request, card);
    assert_eq!(got, Ok(expected));
}

#[rstest]
#[case::a_gain_above_the_eirp_limit(
    limits_of("etsi", "mesh24"), 20.01, 0.0, None, -1, Limit::MaxEirp
)]
#[case::a_feed_loss_above_3_db_does_not_rescue_it(
    limits_of("etsi", "mesh24"), 24.0, 5.0, None, -100, Limit::MaxEirp
)]
#[case::a_negative_request(
    limits_of("etsi", "mesh24"), 5.0, 0.0, Some(-1.0), -100, Limit::Requested
)]
#[case::a_slightly_negative_request(
    limits_of("etsi", "mesh24"), 5.0, 0.0, Some(-0.01), -1, Limit::Requested
)]
#[case::a_tie_below_zero_reports_the_limit(
    limits_of("etsi", "mesh24"), 21.0, 0.0, Some(-1.0), -100, Limit::MaxEirp
)]
#[case::a_negative_request_without_any_profile_limit(
    limits_of("ham-us", "mesh5"), 5.0, 0.0, Some(-3.0), -300, Limit::Requested
)]
#[case::a_negative_conducted_cap(
    power_limits(TestLimits {
        max_eirp: None,
        max_conducted: Some(Dbm::from_whole(-1)),
    }),
    0.0,
    0.0,
    None,
    -100,
    Limit::MaxConducted
)]
fn a_ceiling_below_0_dbm_is_a16(
    #[case] limits: PowerLimits,
    #[case] gain: f64,
    #[case] loss: f64,
    #[case] request: Option<f64>,
    #[case] power: i32,
    #[case] limit: Limit,
) {
    let term = ceiling(limits, antenna(gain, loss), request.map(dbm))
        .expect_err("below 0 dBm")
        .term();
    assert_eq!((term.power().hundredths(), term.limit()), (power, limit));
}

#[rstest]
#[case::zero_gain_and_feed_loss(0.0, 0.0, Ok(()))]
#[case::a_feed_loss_above_3_db_is_kept_not_refused(5.0, 4.5, Ok(()))]
#[case::a_slightly_negative_gain(-0.01, 0.0, Err(AntennaFault::NegativeGain))]
#[case::a_slightly_negative_feed_loss(5.0, -0.01, Err(AntennaFault::NegativeFeedLoss))]
#[case::both_negative(-1.0, -1.0, Err(AntennaFault::NegativeGainAndFeedLoss))]
fn a6_accepts_zero_and_names_each_negative_value(
    #[case] gain: f64,
    #[case] loss: f64,
    #[case] expected: Result<(), AntennaFault>,
) {
    let result = Antenna::new(dbi(gain), db(loss));
    assert_eq!(result.map(|_| ()), expected);
    if let Ok(antenna) = result {
        assert_eq!(
            (antenna.gain(), antenna.feed_loss()),
            (dbi(gain), db(loss)),
            "kept as declared"
        );
    }
}

/// 05 §2.3, ADR-060 item 6: the formula counts the declared feed loss up to 3 dB, in the ceiling
/// and in the power, and the antenna keeps the loss as declared.
#[rstest]
#[case::none(0.0, 0.0)]
#[case::just_below_the_cap(2.99, 2.99)]
#[case::at_the_cap(3.0, 3.0)]
#[case::just_above_the_cap(3.01, 3.0)]
#[case::far_above_the_cap(10.0, 3.0)]
fn the_formula_counts_the_declared_feed_loss_up_to_3_db(
    #[case] declared: f64,
    #[case] counted: f64,
) {
    let antenna = antenna(5.0, declared);
    assert_eq!(antenna.feed_loss(), db(declared), "kept as declared");
    assert_eq!(antenna.counted_feed_loss().get(), db(counted));
    let ceiling = ceiling(limits_of("etsi", "mesh24"), antenna, None).expect("settable");
    let power = ceiling.with_card_max(TxLevel::from_dbm(23));
    assert_eq!(
        (ceiling.feed_loss().get(), power.feed_loss().get()),
        (db(counted), db(counted))
    );
}

#[test]
fn power_limits_keep_each_limit_in_its_place() {
    let limits = power_limits(TestLimits {
        max_eirp: Some(dbm(20.0)),
        max_conducted: Some(dbm(30.0)),
    });
    assert_eq!(
        (limits.max_eirp(), limits.max_conducted()),
        (Some(dbm(20.0)), Some(dbm(30.0)))
    );
    let none = power_limits(TestLimits {
        max_eirp: None,
        max_conducted: None,
    });
    assert_eq!((none.max_eirp(), none.max_conducted()), (None, None));
}

#[rstest]
#[case::etsi_mesh24("mesh24", 5.0, 0.0, None)]
#[case::etsi_mesh24_with_a_request("mesh24", 5.0, 0.0, Some(12.0))]
#[case::etsi_mesh5_with_a_feed_loss_above_3_db("mesh5", 4.9, 4.5, None)]
#[case::etsi_mesh24_below_the_minimum("mesh24", 21.0, 0.0, None)]
fn a_shipped_profiles_band_limits_give_the_same_ceiling(
    #[case] band: &str,
    #[case] gain: f64,
    #[case] loss: f64,
    #[case] request: Option<f64>,
) {
    let profiles = ShippedProfiles::from_json(PROFILES_JSON).expect("the shipped profiles");
    let etsi = profiles.get(ProfileName::Etsi).expect("etsi is shipped");
    let limits = match band {
        "mesh24" => etsi.mesh24().limits(),
        "mesh5" => etsi.mesh5().limits(),
        _ => panic!("no band {band}"),
    };
    assert_eq!(
        super::ceiling(limits, antenna(gain, loss), request.map(dbm)),
        ceiling(
            limits_of("etsi", band),
            antenna(gain, loss),
            request.map(dbm)
        )
    );
}

/// The card's maximum is a level, its own floor: `Settable::card_max` gives what `Settable::new`
/// gives for its term, at every level mac80211 has.
#[test]
fn a_cards_maximum_is_its_own_floor_at_every_level() {
    for dbm in 0..=u8::MAX {
        let card = Settable::card_max(TxLevel::from_dbm(dbm));
        assert_eq!(Settable::new(card.term), Ok(card), "{dbm} dBm");
    }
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
        let limits = power_limits(TestLimits {
            max_eirp: max_eirp.map(Dbm::from_hundredths),
            max_conducted: max_conducted.map(Dbm::from_hundredths),
        });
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
