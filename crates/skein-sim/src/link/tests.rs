// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the link budget: hand calculations, the independent reference's vectors
//! (`tools/link-budget-reference`), properties, and a run's table.

use proptest::prelude::*;
use serde_json::Value as Json;
use skein_common::config::NodeId;
use skein_common::regulatory::Khz;
use skein_common::units::{Db, Dbi, Dbm};

use super::*;
use crate::scenario::{Position, Propagation, Seed};

const VECTORS: &str = include_str!("../../tests/fixtures/link-budget-v1.json");
const MESH24: Khz = Khz::from_mhz(2412);

fn position(x: f64, y: f64, height: f64) -> Position {
    Position {
        point: crate::scenario::Point {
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

fn id(n: u8) -> NodeId {
    NodeId::new(n).expect("test node ID")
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
    let got = budget(
        propagation(3.0, 6.0),
        MESH24,
        &tx,
        &rx,
        StandardNormal::ZERO,
    );
    assert_eq!(got.received, Dbm::from_hundredths(-7510));
    assert_eq!(got.snr.db(), 16);
    assert_eq!(tx.eirp(), Dbm::from_whole(20));
    // A draw of +1 adds σ = 6 dB of loss.
    let shadowed = budget(
        propagation(3.0, 6.0),
        MESH24,
        &tx,
        &rx,
        StandardNormal::new(1.0),
    );
    assert_eq!(shadowed.snr.db(), 10);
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
        let got = budget(model, frequency, &tx, &rx, z);

        let label = format!("{frequency} kHz, {:.2} m", number(case, "distanceM"));
        let d = distance(tx.antenna.position, rx.position);
        assert!((d - number(case, "distanceM")).abs() < 1e-9, "{label}");
        let loss = path_loss(frequency, number(case, "exponent"), d);
        assert!((loss - number(case, "pathLossDb")).abs() < 1e-9, "{label}");
        let received = f64::from(got.received.hundredths()) / 100.0;
        assert!(
            (received - number(case, "receivedDbm")).abs() <= 0.005,
            "{label}: {received}"
        );
        assert_eq!(
            i64::from(got.snr.db()),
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
    let draw = link_draw(seed, id(1), id(4));
    assert!((draw.get() - expected).abs() < 1e-12, "{draw:?}");
    assert_eq!(draw, link_draw(seed, id(4), id(1)));
    assert_ne!(draw, link_draw(Seed::from(8), id(1), id(4)));
}

#[test]
fn antennas_nearer_than_a_metre_count_as_a_metre_apart() {
    let at = |d: f64| path_loss(MESH24, 3.0, d);
    for d in [0.0, 0.25, 1.0] {
        assert!((at(d) - at(1.0)).abs() < 1e-12, "{d} m");
    }
    assert!(at(1.0) > 40.0 && at(1.0) < 40.2, "FSPL at 1 m: {}", at(1.0));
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
    let base = budget(model, at, &tx(0.0), &rx(0.0), StandardNormal::ZERO).received;
    // 4.5 dB of cable: above the TX power formula's 3-dB cap, all of it lost here.
    let lossy = budget(model, at, &tx(4.5), &rx(1.5), StandardNormal::ZERO).received;
    assert_eq!(base - lossy, Db::from_whole(6));
}

#[test]
fn snrs_round_to_the_nearest_db_and_halves_away_from_zero() {
    for (value, whole) in [
        (15.5, 16),
        (-15.5, -16),
        (15.49, 15),
        (-15.49, -15),
        (-0.5, -1),
        (0.4, 0),
        (1e30, i32::MAX),
        (-1e30, i32::MIN),
    ] {
        assert_eq!(super::budget::nearest(value), whole, "{value}");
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
            budget(model, MESH24, &tx, &antenna(position(d, 0.0, 1.5), 5.0, 0.0), StandardNormal::ZERO)
        };
        let (a, b) = (at(near), at(near + extra));
        prop_assert!(b.received <= a.received);
        prop_assert!(b.snr <= a.snr);
    }

    #[test]
    fn a_link_with_equal_ends_is_the_same_both_ways(
        x in -1_000.0_f64..1_000.0,
        y in -1_000.0_f64..1_000.0,
        a in 1_u8..=254,
        b in 1_u8..=254,
    ) {
        let seed = Seed::from(42);
        let z = link_draw(seed, id(a), id(b));
        prop_assert_eq!(z, link_draw(seed, id(b), id(a)));
        let ends = [position(0.0, 0.0, 1.5), position(x, y, 1.5)];
        let tx = |i: usize| Transmitter { antenna: antenna(ends[i], 5.0, 0.0), power: Dbm::from_whole(15) };
        let model = propagation(3.0, 6.0);
        let there = budget(model, MESH24, &tx(0), &tx(1).antenna, z);
        let back = budget(model, MESH24, &tx(1), &tx(0).antenna, z);
        prop_assert_eq!(there, back);
    }
}
