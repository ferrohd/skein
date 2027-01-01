// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the link budget: hand calculations, the independent reference's vectors
//! (`tools/link-budget-reference`), properties, and a run's table.

use std::time::Duration;

use proptest::prelude::*;
use rstest::rstest;
use serde_json::Value as Json;
use skein_common::radio::Band::{Mesh5, Mesh24};
use skein_common::radio::{Band, Khz, TxLevel};
use skein_common::testing::node_id;
use skein_common::units::{Db, Dbi, Dbm};
use skein_config::fixtures::{DEFAULTS_TOML, PROFILES_JSON};

use super::budget::{
    Antenna, Impairment, LinkImpairment, NotFinite, Transmitter, budget, distance, path_loss,
    power_sum,
};
use super::impairments::{Effect, Impairments};
use super::shadowing::{StandardNormal, link_draw};
use super::*;
use crate::geo::{Point, Position};
use crate::ids::{Link, Seed};
use crate::propagation::Propagation;
use crate::scenario::{
    Action, Event, ImageConfig, JamLength, LinkChange, OnBands, Scenario, Timeline,
};
use crate::testing::static_node;
use crate::units::{Attenuation, Distance, PathLossExponent, PositiveSeconds};

const VECTORS: &str = include_str!("../../tests/fixtures/link-budget-v1.json");
const MESH24: Khz = Khz::from_mhz(2412);

fn position(x: f64, y: f64, height: f64) -> Position {
    Position {
        point: Point {
            x: x.try_into().expect("metres"),
            y: y.try_into().expect("metres"),
        },
        height: height.try_into().expect("height"),
    }
}

fn propagation(exponent: f64, shadowing: f64) -> Propagation {
    Propagation::LogNormalShadowing {
        exponent: exponent.try_into().expect("exponent"),
        shadowing: shadowing.try_into().expect("shadowing"),
    }
}

fn antenna(position: Position, gain: f64, feed_loss: f64) -> Antenna {
    Antenna {
        position,
        gain: Dbi::try_from(gain).expect("finite"),
        feed_loss: Db::try_from(feed_loss).expect("finite"),
    }
}

fn link(a: u8, b: u8) -> Link {
    Link::new(node_id(a), node_id(b)).expect("two nodes")
}

fn exponent(n: f64) -> PathLossExponent {
    n.try_into().expect("exponent")
}

fn metres(d: f64) -> Distance {
    d.try_into().expect("distance")
}

/// A budget the test's inputs keep finite.
fn finite(budget: Result<Budget, NotFinite>) -> Budget {
    budget.expect("a finite budget")
}

#[test]
fn a_100_m_link_on_channel_1_by_hand() {
    // FSPL(1 m, 2412 MHz) = 20·log10(4π · 2.412e9 / 299 792 458) = 40.0953 dB; 100 m at n = 3 adds
    // 60 dB. 15 dBm + 5 dBi = 20 dBm EIRP, 5 dBi at the receiver: −75.10 dBm, 15.90 dB over −91 dBm.
    let tx = Transmitter {
        antenna: antenna(position(0.0, 0.0, 1.5), 5.0, 0.0),
        power: Dbm::from_whole(15),
    };
    let rx = antenna(position(100.0, 0.0, 1.5), 5.0, 0.0);
    let got = finite(budget(
        propagation(3.0, 6.0),
        MESH24,
        &tx,
        &rx,
        StandardNormal::ZERO,
        Impairment::NONE,
    ));
    assert_eq!(got.received(), Dbm::from_hundredths(-7510));
    assert_eq!(got.snr().db(), 16);
    // The node's radio reports SNR + noise level, whole: −91 + 16.
    assert_eq!(got.rssi(), Dbm::from_whole(-75));
    assert_eq!(tx.eirp(), Dbm::from_whole(20));
    // A draw of +1 adds σ = 6 dB of loss.
    let shadowed = finite(budget(
        propagation(3.0, 6.0),
        MESH24,
        &tx,
        &rx,
        StandardNormal::new(1.0),
        Impairment::NONE,
    ));
    assert_eq!(shadowed.snr().db(), 10);
}

#[test]
fn a_budget_beyond_any_finite_number_is_not_finite_not_a_made_up_power() {
    let tx = |x: f64| Transmitter {
        antenna: antenna(position(x, 0.0, 1.5), 5.0, 0.0),
        power: Dbm::from_whole(15),
    };
    let rx = |x: f64| antenna(position(x, 0.0, 1.5), 5.0, 0.0);
    // An exponent near the largest f64 at under a metre: the distance term is 0, the loss finite.
    let near = budget(
        propagation(1e308, 0.0),
        MESH24,
        &tx(0.0),
        &rx(0.5),
        StandardNormal::ZERO,
        Impairment::NONE,
    );
    assert!(near.is_ok(), "{near:?}");
    // The same exponent at 100 m: an infinite loss.
    let far = budget(
        propagation(1e308, 0.0),
        MESH24,
        &tx(0.0),
        &rx(100.0),
        StandardNormal::ZERO,
        Impairment::NONE,
    );
    assert_eq!(far, Err(NotFinite));
    // Antennas farther apart than any finite distance.
    let apart = budget(
        propagation(3.0, 0.0),
        MESH24,
        &tx(-1e308),
        &rx(1e308),
        StandardNormal::ZERO,
        Impairment::NONE,
    );
    assert_eq!(apart, Err(NotFinite));
    assert_eq!(
        distance(position(-1e308, 0.0, 0.0), position(1e308, 0.0, 0.0)),
        None
    );
}

#[test]
fn every_budget_matches_the_reference() {
    let json: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    let cases = json["budgets"].as_array().expect("budgets");
    assert!(cases.len() >= 10, "the fixture has its cases");
    let number = |case: &Json, key: &str| case[key].as_f64().expect(key);
    let point = |case: &Json, key: &str| {
        let p: Vec<f64> = case[key]
            .as_array()
            .expect(key)
            .iter()
            .map(|v| v.as_f64().expect("coordinate"))
            .collect();
        position(p[0], p[1], p[2])
    };
    for case in cases {
        let tx = Transmitter {
            antenna: antenna(
                point(case, "txPosition"),
                number(case, "txGainDbi"),
                number(case, "txFeedLossDb"),
            ),
            power: Dbm::try_from(number(case, "txPowerDbm")).expect("finite"),
        };
        let rx = antenna(
            point(case, "rxPosition"),
            number(case, "rxGainDbi"),
            number(case, "rxFeedLossDb"),
        );
        let frequency = Khz::from_khz(
            u32::try_from(case["frequencyKhz"].as_u64().expect("frequency")).expect("kHz"),
        );
        let model = propagation(number(case, "exponent"), number(case, "shadowingDb"));
        let z = StandardNormal::new(number(case, "z"));
        let got = finite(budget(model, frequency, &tx, &rx, z, Impairment::NONE));

        let label = format!("{frequency} kHz, {:.2} m", number(case, "distanceM"));
        let d = distance(tx.antenna.position, rx.position).expect("finite");
        assert!(
            (d.get() - number(case, "distanceM")).abs() < 1e-9,
            "{label}"
        );
        let loss = path_loss(frequency, exponent(number(case, "exponent")), d);
        assert!((loss - number(case, "pathLossDb")).abs() < 1e-9, "{label}");
        let received = f64::from(got.received().hundredths()) / 100.0;
        assert!(
            (received - number(case, "receivedDbm")).abs() <= 0.005,
            "{label}: {received}"
        );
        assert_eq!(
            i64::from(got.snr().db()),
            case["snrDb"].as_i64().expect("SNR"),
            "{label}"
        );
    }
}

#[test]
fn a_links_draw_is_the_references_and_the_same_both_ways() {
    let json: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    // The reference's 150-m cases use the draw of the link 1–4 in the run of seed 7.
    let expected = json["budgets"]
        .as_array()
        .expect("budgets")
        .iter()
        .find(|c| (c["distanceM"].as_f64().expect("distance") - 150.0).abs() < 1e-9)
        .and_then(|c| c["z"].as_f64())
        .expect("a 150-m case");
    let seed = Seed::from(7);
    let draw = link_draw(seed, link(1, 4));
    assert!((draw.get() - expected).abs() < 1e-12, "{draw:?}");
    assert_eq!(draw, link_draw(seed, link(4, 1)));
    assert_ne!(draw, link_draw(Seed::from(8), link(1, 4)));
}

/// The path loss on channel 1 at `d` metres, at n = 3.
fn loss_at(d: f64) -> f64 {
    path_loss(MESH24, exponent(3.0), metres(d))
}

#[rstest]
#[case::together(0.0)]
#[case::a_quarter_of_a_metre_apart(0.25)]
#[case::a_metre_apart(1.0)]
fn antennas_nearer_than_a_metre_count_as_a_metre_apart(#[case] d: f64) {
    assert!((loss_at(d) - loss_at(1.0)).abs() < 1e-12);
}

#[test]
fn the_loss_at_a_metre_is_the_free_space_loss() {
    let at = loss_at(1.0);
    assert!(at > 40.0 && at < 40.2, "FSPL at 1 m: {at}");
}

#[test]
fn feed_losses_count_in_full_on_both_ends() {
    let tx = |feed_loss: f64| Transmitter {
        antenna: antenna(position(0.0, 0.0, 1.5), 8.0, feed_loss),
        power: Dbm::from_whole(22),
    };
    let rx = |feed_loss: f64| antenna(position(80.0, 60.0, 1.5), 2.0, feed_loss);
    let model = propagation(3.3, 8.0);
    let at = Khz::from_mhz(5660);
    let base = finite(budget(
        model,
        at,
        &tx(0.0),
        &rx(0.0),
        StandardNormal::ZERO,
        Impairment::NONE,
    ))
    .received();
    // 4.5 dB of cable: above the TX power formula's 3-dB cap, all of it lost here.
    let lossy = finite(budget(
        model,
        at,
        &tx(4.5),
        &rx(1.5),
        StandardNormal::ZERO,
        Impairment::NONE,
    ))
    .received();
    assert_eq!(base - lossy, Db::from_whole(6));
}

#[rstest]
#[case::a_positive_half(15.5, 16)]
#[case::a_negative_half(-15.5, -16)]
#[case::just_inside_a_positive_half(15.49, 15)]
#[case::just_inside_a_negative_half(-15.49, -15)]
#[case::half_below_zero(-0.5, -1)]
#[case::below_half_above_zero(0.4, 0)]
#[case::beyond_the_largest(1e30, i32::MAX)]
#[case::beyond_the_smallest(-1e30, i32::MIN)]
fn snrs_round_to_the_nearest_db_and_halves_away_from_zero(#[case] value: f64, #[case] whole: i32) {
    assert_eq!(super::budget::nearest(value), Some(whole));
}

#[rstest]
#[case::not_a_number(f64::NAN)]
#[case::infinity(f64::INFINITY)]
#[case::negative_infinity(f64::NEG_INFINITY)]
fn a_value_that_is_not_finite_has_no_nearest_db(#[case] value: f64) {
    assert_eq!(super::budget::nearest(value), None);
}

// 10·log10(2) = 3.0103 dB; 10·log10(1.1) = 0.4139 dB; a power 109 dB below adds 5e-11 dB.
#[rstest]
#[case::two_equal_powers(-91.0, -91.0, -87.989_700_043_360_19)]
#[case::a_tenth_of_the_other(-91.0, -81.0, -80.586_073_148_417_75)]
#[case::the_other_a_tenth(-81.0, -91.0, -80.586_073_148_417_75)]
#[case::a_power_far_below(-91.0, -200.0, -91.0)]
#[case::a_power_far_above(30.0, -91.0, 30.0)]
fn powers_add_in_milliwatts(#[case] a: f64, #[case] b: f64, #[case] sum: f64) {
    assert!(
        (power_sum(a, b) - sum).abs() < 1e-9,
        "{a} ⊕ {b}: {}",
        power_sum(a, b)
    );
}

/// The 100-m link on channel 1 by hand (−75.0954 dBm, 15.90 dB over −91 dBm), with an
/// `attenuation` (dB) and a jammer of `interference` (dBm) at the receiver, if any.
fn by_hand_impaired(attenuation: Option<f64>, interference: Option<i16>) -> Budget {
    let tx = Transmitter {
        antenna: antenna(position(0.0, 0.0, 1.5), 5.0, 0.0),
        power: Dbm::from_whole(15),
    };
    let rx = antenna(position(100.0, 0.0, 1.5), 5.0, 0.0);
    finite(budget(
        propagation(3.0, 6.0),
        MESH24,
        &tx,
        &rx,
        StandardNormal::ZERO,
        Impairment {
            link: attenuation.map(degraded_by),
            interference: interference.map(Dbm::from_whole),
        },
    ))
}

/// A degradation of `db`.
fn degraded_by(db: f64) -> LinkImpairment {
    LinkImpairment::Degraded(Attenuation::try_from(db).expect("above 0"))
}

// Noise with a jammer at −85 dBm: −91 ⊕ −85 = −84.0270 dBm, so 8.93 dB; at −91 dBm,
// −87.9897 dBm and 12.89 dB.
#[rstest]
#[case::neither(None, None, -7510, 16)]
#[case::an_attenuation(Some(10.0), None, -8510, 6)]
#[case::a_fractional_attenuation(Some(2.5), None, -7760, 13)]
#[case::a_jammer(None, Some(-85), -7510, 9)]
#[case::a_jammer_at_the_noise_level(None, Some(-91), -7510, 13)]
#[case::both(Some(10.0), Some(-85), -8510, -1)]
fn an_attenuation_lowers_the_received_power_and_a_jammer_only_the_snr(
    #[case] attenuation: Option<f64>,
    #[case] interference: Option<i16>,
    #[case] received: i32,
    #[case] snr: i32,
) {
    let got = by_hand_impaired(attenuation, interference);
    assert_eq!(got.received(), Dbm::from_hundredths(received));
    assert_eq!(got.snr().db(), snr);
    assert_eq!(got.impairment().link, attenuation.map(degraded_by));
    assert_eq!(got.unicast_data(), UnicastData::Carried);
}

// The by-hand link's −75.10 dBm and 16 dB, as without the gray link (ADR-204); a jammer at
// −85 dBm takes the SNR to 9 dB, as on a link that is not gray.
#[rstest]
#[case::alone(None, 16)]
#[case::jammed(Some(-85), 9)]
fn a_gray_link_keeps_its_budget_and_loses_its_unicast_data(
    #[case] interference: Option<i16>,
    #[case] snr: i32,
) {
    let tx = Transmitter {
        antenna: antenna(position(0.0, 0.0, 1.5), 5.0, 0.0),
        power: Dbm::from_whole(15),
    };
    let rx = antenna(position(100.0, 0.0, 1.5), 5.0, 0.0);
    let impairment = Impairment {
        link: Some(LinkImpairment::Gray),
        interference: interference.map(Dbm::from_whole),
    };
    let got = finite(budget(
        propagation(3.0, 6.0),
        MESH24,
        &tx,
        &rx,
        StandardNormal::ZERO,
        impairment,
    ));
    assert_eq!(got.received(), Dbm::from_hundredths(-7510));
    assert_eq!(got.snr().db(), snr);
    assert_eq!(got.unicast_data(), UnicastData::Lost);
}

fn degrade(at: u64, [a, b]: [u8; 2], bands: OnBands, db: f64) -> Event {
    Event {
        at: Duration::from_secs(at),
        action: Action::Link {
            link: link(a, b),
            bands,
            change: LinkChange::Degrade(Attenuation::try_from(db).expect("above 0")),
        },
    }
}

fn on_link(at: u64, [a, b]: [u8; 2], change: LinkChange) -> Event {
    Event {
        at: Duration::from_secs(at),
        action: Action::Link {
            link: link(a, b),
            bands: OnBands::Both,
            change,
        },
    }
}

fn jam(at: u64, node: u8, band: Band, dbm: i16, seconds: Option<f64>) -> Event {
    Event {
        at: Duration::from_secs(at),
        action: Action::Jam {
            node: node_id(node),
            band,
            interference: Dbm::from_whole(dbm),
            length: seconds.map_or(JamLength::UntilTheEnd, |s| {
                JamLength::For(PositiveSeconds::try_from(s).expect("above 0"))
            }),
        },
    }
}

/// A link's budget without impairments.
const UNIMPAIRED: Effect = Effect::Budget(Impairment::NONE);

/// A link's budget with an `attenuation` (dB) and a jammer of `interference` (dBm), if any.
fn impaired(attenuation: Option<f64>, interference: Option<i16>) -> Effect {
    Effect::Budget(Impairment {
        link: attenuation.map(degraded_by),
        interference: interference.map(Dbm::from_whole),
    })
}

/// A gray link's budget, with a jammer of `interference` (dBm) if any.
fn gray(interference: Option<i16>) -> Effect {
    Effect::Budget(Impairment {
        link: Some(LinkImpairment::Gray),
        interference: interference.map(Dbm::from_whole),
    })
}

/// The events in force at `t` seconds of a timeline of degradations, jammers, cuts and restores.
fn in_force_at(t: f64) -> Impairments {
    let timeline = Timeline::unchecked([
        degrade(10, [4, 1], OnBands::One(Band::Mesh24), 6.0),
        jam(15, 4, Band::Mesh24, -85, Some(10.0)),
        on_link(20, [1, 4], LinkChange::Cut),
        on_link(20, [9, 4], LinkChange::Cut),
        on_link(30, [4, 1], LinkChange::Restore),
        jam(40, 7, Band::Mesh5, -90, None),
        degrade(40, [1, 7], OnBands::Both, 3.0),
        degrade(45, [1, 7], OnBands::Both, 9.0),
        Event {
            at: Duration::from_secs(50),
            action: Action::Link {
                link: link(7, 1),
                bands: OnBands::One(Band::Mesh24),
                change: LinkChange::Restore,
            },
        },
        on_link(55, [1, 9], LinkChange::Gray),
        on_link(55, [4, 7], LinkChange::Gray),
        on_link(60, [9, 1], LinkChange::Cut),
        on_link(65, [1, 9], LinkChange::Restore),
    ]);
    Impairments::at(&timeline, Duration::from_secs_f64(t))
}

#[rstest]
#[case::nothing_at_the_start(0.0, Mesh24, 1, 4, UNIMPAIRED)]
#[case::nothing_before_the_degradation(9.9, Mesh24, 1, 4, UNIMPAIRED)]
#[case::the_degradation_from_its_start(10.0, Mesh24, 1, 4, impaired(Some(6.0), None))]
#[case::the_degradation_the_other_way(10.0, Mesh24, 4, 1, impaired(Some(6.0), None))]
#[case::the_degradation_on_its_band_alone(10.0, Mesh5, 1, 4, UNIMPAIRED)]
// The jammer near node 4: the links into it, and only those.
#[case::the_jammer_on_the_degraded_link_into_its_node(
    15.0,
    Mesh24,
    1,
    4,
    impaired(Some(6.0), Some(-85))
)]
#[case::no_jammer_on_the_degraded_link_out_of_its_node(
    15.0,
    Mesh24,
    4,
    1,
    impaired(Some(6.0), None)
)]
#[case::the_jammer_on_another_link_into_its_node(15.0, Mesh24, 7, 4, impaired(None, Some(-85)))]
#[case::no_jammer_on_another_link_out_of_its_node(15.0, Mesh24, 4, 7, UNIMPAIRED)]
#[case::no_jammer_on_another_band(15.0, Mesh5, 7, 4, UNIMPAIRED)]
#[case::the_cut_on_mesh24(20.0, Mesh24, 1, 4, Effect::Cut)]
#[case::the_cut_on_mesh5_the_other_way(20.0, Mesh5, 4, 1, Effect::Cut)]
#[case::the_jammer_just_before_its_end(24.9, Mesh24, 7, 4, impaired(None, Some(-85)))]
// The jammer's end is excluded; the cut lasts until its restore, which ends the degradation too.
#[case::no_jammer_at_its_end(25.0, Mesh24, 7, 4, UNIMPAIRED)]
#[case::the_cut_until_its_restore(25.0, Mesh24, 1, 4, Effect::Cut)]
#[case::the_restore(30.0, Mesh24, 1, 4, UNIMPAIRED)]
#[case::the_restore_on_both_bands(30.0, Mesh5, 4, 1, UNIMPAIRED)]
// Another link's cut stays.
#[case::another_links_cut_on_mesh24(30.0, Mesh24, 4, 9, Effect::Cut)]
#[case::another_links_cut_on_mesh5(30.0, Mesh5, 9, 4, Effect::Cut)]
#[case::a_degradation_and_a_jammer_into_its_node(40.0, Mesh5, 1, 7, impaired(Some(3.0), Some(-90)))]
#[case::the_degradation_out_of_the_jammers_node(40.0, Mesh5, 7, 1, impaired(Some(3.0), None))]
#[case::the_degradation_on_the_band_without_the_jammer(
    40.0,
    Mesh24,
    1,
    7,
    impaired(Some(3.0), None)
)]
// A degradation of a degraded link takes its place; a jammer without an end lasts.
#[case::a_second_degradation_in_place_of_the_first(
    45.0,
    Mesh5,
    1,
    7,
    impaired(Some(9.0), Some(-90))
)]
// A degraded link restored on one band.
#[case::restored_on_its_band(50.0, Mesh24, 1, 7, UNIMPAIRED)]
#[case::restored_on_its_band_the_other_way(50.0, Mesh24, 7, 1, UNIMPAIRED)]
#[case::still_degraded_on_the_other_band(50.0, Mesh5, 1, 7, impaired(Some(9.0), Some(-90)))]
// A gray link: both directions, both bands, its budget kept; the jammer near node 7 on the link into
// it; then cut, and its restore leaves it as propagation gives it (ADR-204).
#[case::nothing_before_the_gray_link(54.9, Mesh24, 1, 9, UNIMPAIRED)]
#[case::the_gray_link_from_its_start(55.0, Mesh24, 1, 9, gray(None))]
#[case::the_gray_link_the_other_way_on_mesh5(55.0, Mesh5, 9, 1, gray(None))]
#[case::the_jammer_on_a_gray_link_into_its_node(55.0, Mesh5, 4, 7, gray(Some(-90)))]
#[case::no_jammer_on_the_gray_link_out_of_its_node(55.0, Mesh5, 7, 4, gray(None))]
#[case::the_gray_link_cut(60.0, Mesh24, 1, 9, Effect::Cut)]
#[case::the_gray_link_restored_after_its_cut(65.0, Mesh5, 9, 1, UNIMPAIRED)]
#[case::a_jammer_without_an_end_until_the_end(3600.0, Mesh5, 1, 7, impaired(Some(9.0), Some(-90)))]
#[case::a_cut_without_a_restore_until_the_end(3600.0, Mesh24, 4, 9, Effect::Cut)]
fn the_events_in_force_at_a_time_act_on_each_direction_of_a_link(
    #[case] t: f64,
    #[case] band: Band,
    #[case] from: u8,
    #[case] to: u8,
    #[case] expected: Effect,
) {
    assert_eq!(
        in_force_at(t).on(band, node_id(from), node_id(to)),
        expected
    );
}

/// The timeline of a scenario with `events` as loading it makes it: nodes 1 and 3 on the ground,
/// node 2 flying (`uas`: no mesh5, 05 A4).
fn loaded(events: &str) -> Timeline {
    let text = format!(
        "name = \"test\"\nduration_s = 60\nseed = 1\n[settings]\nnode.mounting = \"ground\"\n\
         {}{}[nodes.settings]\nnode.mounting = \"uas\"\n{}{events}",
        static_node(1, 0.0),
        static_node(2, 100.0),
        static_node(3, 200.0)
    );
    Scenario::from_text(&text)
        .unwrap_or_else(|e| panic!("{e}"))
        .events()
        .clone()
}

#[rstest]
// Node 2 runs no mesh5 (ADR-107): its links are cut or degraded on mesh24 alone.
#[case::a_cut_to_the_uas_node_on_mesh24(Mesh24, 1, 2, Effect::Cut)]
#[case::a_cut_from_the_uas_node_on_mesh24(Mesh24, 2, 1, Effect::Cut)]
#[case::no_cut_to_the_uas_node_on_mesh5(Mesh5, 1, 2, UNIMPAIRED)]
#[case::no_cut_from_the_uas_node_on_mesh5(Mesh5, 2, 1, UNIMPAIRED)]
#[case::a_degradation_from_the_uas_node_on_mesh24(Mesh24, 2, 3, impaired(Some(6.0), None))]
#[case::a_degradation_to_the_uas_node_on_mesh24(Mesh24, 3, 2, impaired(Some(6.0), None))]
#[case::no_degradation_from_the_uas_node_on_mesh5(Mesh5, 2, 3, UNIMPAIRED)]
#[case::no_degradation_to_the_uas_node_on_mesh5(Mesh5, 3, 2, UNIMPAIRED)]
// Nodes 1 and 3 run both.
#[case::a_cut_between_ground_nodes_on_mesh24(Mesh24, 1, 3, Effect::Cut)]
#[case::a_cut_between_ground_nodes_on_mesh5(Mesh5, 1, 3, Effect::Cut)]
#[case::a_cut_between_ground_nodes_on_mesh5_the_other_way(Mesh5, 3, 1, Effect::Cut)]
fn a_link_event_without_a_band_acts_on_the_bands_both_nodes_run(
    #[case] band: Band,
    #[case] from: u8,
    #[case] to: u8,
    #[case] expected: Effect,
) {
    let timeline = loaded(
        "[[events]]\nat_s = 10\nkind = \"link_cut\"\nnodes = [1, 2]\n\
         [[events]]\nat_s = 10\nkind = \"link_cut\"\nnodes = [3, 1]\n\
         [[events]]\nat_s = 10\nkind = \"link_degrade\"\nnodes = [3, 2]\nattenuation_db = 6\n",
    );
    let now = Impairments::at(&timeline, Duration::from_secs(10));
    assert_eq!(now.on(band, node_id(from), node_id(to)), expected);
}

/// The link plan of nodes 1 and 4, 50 m apart on the ground in the etsi profile and one mesh, on
/// the node image's configuration `image`.
fn two_nodes(image: &ImageConfig) -> LinkPlan {
    let text = format!(
        "name = \"test\"\nduration_s = 60\nseed = 7\n\
         [settings]\nnode.profile = \"etsi\"\nnode.mounting = \"ground\"\nmesh.name = \"a\"\n{}{}",
        static_node(1, 0.0),
        static_node(4, 50.0)
    );
    let run = Scenario::from_text(&text)
        .unwrap_or_else(|e| panic!("{e}"))
        .into_default_run();
    LinkPlan::new(&run, image)
}

#[test]
fn a_radio_without_its_card_max_leaves_the_plan_without_cards_and_is_named() {
    // Node 4's cards are missing: its mesh24 radio is the plan's first, band by band, node by node.
    let carded = two_nodes(&ImageConfig::reference())
        .with_cards(|node, _| (node != node_id(4)).then_some(TxLevel::from_dbm(20)));
    assert_eq!(
        carded.err(),
        Some(CardMaxMissing {
            node: node_id(4),
            band: Mesh24,
            frequency: Khz::from_mhz(2412),
        })
    );
}

#[test]
fn with_every_card_max_a_link_only_the_card_limits_gets_its_budget_and_the_others_stay() {
    // A profile without an EIRP term on mesh5 (as the ham profiles): only the card limits mesh5.
    let profiles = PROFILES_JSON.replacen("\"maxEirpDbm\": 27", "\"maxEirpDbm\": null", 1);
    assert_ne!(profiles, PROFILES_JSON, "etsi's mesh5 EIRP term removed");
    let plan = two_nodes(&ImageConfig::new(DEFAULTS_TOML.to_owned(), profiles));
    let carded = plan
        .clone()
        .with_cards(|_, _| Some(TxLevel::from_dbm(20)))
        .expect("every card");
    let (without, with) = (plan.at(Duration::ZERO), carded.at(Duration::ZERO));
    assert_eq!(without.rows.len(), 4);
    assert_eq!(with.rows.len(), 4);
    for (row, carded) in without.rows.iter().zip(&with.rows) {
        assert_eq!(
            (row.band, row.from, row.to),
            (carded.band, carded.from, carded.to)
        );
        match row.band {
            // etsi's mesh24: 15 dBm, below the card's 20.
            Mesh24 => assert_eq!(row.outcome, Outcome::from(carded.outcome)),
            Mesh5 => {
                assert_eq!(row.outcome, Outcome::TxPowerAtRunTime);
                assert!(
                    matches!(carded.outcome, CardedOutcome::Budget(_)),
                    "{carded:?}"
                );
            }
        }
    }
}

proptest! {
    #[test]
    fn farther_never_receives_more(
        near in 0.0_f64..2_000.0,
        extra in 0.0_f64..2_000.0,
        exponent in 1.5_f64..5.0,
    ) {
        let model = propagation(exponent, 0.0);
        let tx = Transmitter {
            antenna: antenna(position(0.0, 0.0, 1.5), 5.0, 0.0),
            power: Dbm::from_whole(20),
        };
        let at = |d: f64| {
            finite(budget(model, MESH24, &tx, &antenna(position(d, 0.0, 1.5), 5.0, 0.0), StandardNormal::ZERO, Impairment::NONE))
        };
        let (a, b) = (at(near), at(near + extra));
        prop_assert!(b.received() <= a.received());
        prop_assert!(b.snr() <= a.snr());
        prop_assert!(b.rssi() <= a.rssi());
    }

    #[test]
    fn a_link_with_equal_ends_is_the_same_both_ways(
        x in -1_000.0_f64..1_000.0,
        y in -1_000.0_f64..1_000.0,
        (a, b) in (1_u8..=254, 1_u8..=254).prop_filter("two nodes", |(a, b)| a != b),
    ) {
        let seed = Seed::from(42);
        let z = link_draw(seed, link(a, b));
        prop_assert_eq!(z, link_draw(seed, link(b, a)));
        let ends = [position(0.0, 0.0, 1.5), position(x, y, 1.5)];
        let tx = |i: usize| Transmitter { antenna: antenna(ends[i], 5.0, 0.0), power: Dbm::from_whole(15) };
        let model = propagation(3.0, 6.0);
        let there = finite(budget(model, MESH24, &tx(0), &tx(1).antenna, z, Impairment::NONE));
        let back = finite(budget(model, MESH24, &tx(1), &tx(0).antenna, z, Impairment::NONE));
        prop_assert_eq!(there, back);
    }
}
