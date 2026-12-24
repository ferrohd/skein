// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the link budget: hand calculations, the independent reference's vectors
//! (`tools/link-budget-reference`), properties, and a run's table.

use proptest::prelude::*;
use serde_json::Value as Json;
use skein_common::identity::NodeId;
use skein_common::regulatory::Khz;
use skein_common::units::{Db, Dbi, Dbm};

use std::time::Duration;

use skein_common::regulatory::Band;

use super::budget::{Antenna, NotFinite, Transmitter, budget, distance, path_loss, power_sum};
use super::impairments::{Effect, Impairments};
use super::shadowing::{StandardNormal, link_draw};
use super::*;
use crate::geo::{Point, Position};
use crate::ids::{Link, Seed};
use crate::propagation::Propagation;
use crate::scenario::{Action, Event, JamLength, LinkChange, OnBands, Scenario, Timeline};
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

fn id(n: u8) -> NodeId {
    NodeId::new(n).expect("test node ID")
}

fn link(a: u8, b: u8) -> Link {
    Link::new(id(a), id(b)).expect("two nodes")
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

#[test]
fn antennas_nearer_than_a_metre_count_as_a_metre_apart() {
    let at = |d: f64| path_loss(MESH24, exponent(3.0), metres(d));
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
        assert_eq!(super::budget::nearest(value), Some(whole), "{value}");
    }
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(super::budget::nearest(value), None, "{value}");
    }
}

#[test]
fn powers_add_in_milliwatts() {
    // 10·log10(2) = 3.0103 dB; 10·log10(1.1) = 0.4139 dB; a power 109 dB below adds 5e-11 dB.
    for (a, b, sum) in [
        (-91.0, -91.0, -87.989_700_043_360_19),
        (-91.0, -81.0, -80.586_073_148_417_75),
        (-81.0, -91.0, -80.586_073_148_417_75),
        (-91.0, -200.0, -91.0),
        (30.0, -91.0, 30.0),
    ] {
        assert!(
            (power_sum(a, b) - sum).abs() < 1e-9,
            "{a} ⊕ {b}: {}",
            power_sum(a, b)
        );
    }
}

#[test]
fn an_attenuation_lowers_the_received_power_and_a_jammer_only_the_snr() {
    // The 100-m link on channel 1 by hand: −75.0954 dBm, 15.90 dB over −91 dBm.
    let tx = Transmitter {
        antenna: antenna(position(0.0, 0.0, 1.5), 5.0, 0.0),
        power: Dbm::from_whole(15),
    };
    let rx = antenna(position(100.0, 0.0, 1.5), 5.0, 0.0);
    let at = |attenuation: Option<f64>, interference: Option<i16>| {
        finite(budget(
            propagation(3.0, 6.0),
            MESH24,
            &tx,
            &rx,
            StandardNormal::ZERO,
            Impairment {
                attenuation: attenuation.map(|db| Attenuation::try_from(db).expect("above 0")),
                interference: interference.map(Dbm::from_whole),
            },
        ))
    };
    // Noise with a jammer at −85 dBm: −91 ⊕ −85 = −84.0270 dBm, so 8.93 dB; at −91 dBm,
    // −87.9897 dBm and 12.89 dB.
    for (attenuation, interference, received, snr) in [
        (None, None, -7510, 16),
        (Some(10.0), None, -8510, 6),
        (Some(2.5), None, -7760, 13),
        (None, Some(-85), -7510, 9),
        (None, Some(-91), -7510, 13),
        (Some(10.0), Some(-85), -8510, -1),
    ] {
        let got = at(attenuation, interference);
        let case = format!("{attenuation:?} dB, jammer {interference:?} dBm");
        assert_eq!(got.received(), Dbm::from_hundredths(received), "{case}");
        assert_eq!(got.snr().db(), snr, "{case}");
        assert_eq!(
            got.impairment().attenuation.map(Attenuation::get),
            attenuation.map(|db| Db::try_from(db).expect("finite")),
            "{case}"
        );
    }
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
            node: id(node),
            band,
            interference: Dbm::from_whole(dbm),
            length: seconds.map_or(JamLength::UntilTheEnd, |s| {
                JamLength::For(PositiveSeconds::try_from(s).expect("above 0"))
            }),
        },
    }
}

#[test]
fn the_events_in_force_at_a_time_act_on_each_direction_of_a_link() {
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
    ]);
    let none = Effect::Budget(Impairment::NONE);
    let impaired = |attenuation: Option<f64>, interference: Option<i16>| {
        Effect::Budget(Impairment {
            attenuation: attenuation.map(|db| Attenuation::try_from(db).expect("above 0")),
            interference: interference.map(Dbm::from_whole),
        })
    };
    let (m24, m5) = (Band::Mesh24, Band::Mesh5);
    for (t, band, from, to, expected) in [
        (0.0, m24, 1, 4, none),
        (9.9, m24, 1, 4, none),
        (10.0, m24, 1, 4, impaired(Some(6.0), None)),
        (10.0, m24, 4, 1, impaired(Some(6.0), None)),
        (10.0, m5, 1, 4, none),
        // The jammer near node 4: the links into it, and only those.
        (15.0, m24, 1, 4, impaired(Some(6.0), Some(-85))),
        (15.0, m24, 4, 1, impaired(Some(6.0), None)),
        (15.0, m24, 7, 4, impaired(None, Some(-85))),
        (15.0, m24, 4, 7, none),
        (15.0, m5, 7, 4, none),
        (20.0, m24, 1, 4, Effect::Cut),
        (20.0, m5, 4, 1, Effect::Cut),
        (24.9, m24, 7, 4, impaired(None, Some(-85))),
        // The jammer's end is excluded; the cut lasts until its restore, which ends the
        // degradation too.
        (25.0, m24, 7, 4, none),
        (25.0, m24, 1, 4, Effect::Cut),
        (30.0, m24, 1, 4, none),
        (30.0, m5, 4, 1, none),
        // Another link's cut stays.
        (30.0, m24, 4, 9, Effect::Cut),
        (30.0, m5, 9, 4, Effect::Cut),
        (40.0, m5, 1, 7, impaired(Some(3.0), Some(-90))),
        (40.0, m5, 7, 1, impaired(Some(3.0), None)),
        (40.0, m24, 1, 7, impaired(Some(3.0), None)),
        // A degradation of a degraded link takes its place; a jammer without an end lasts.
        (45.0, m5, 1, 7, impaired(Some(9.0), Some(-90))),
        // A degraded link restored on one band.
        (50.0, m24, 1, 7, none),
        (50.0, m24, 7, 1, none),
        (50.0, m5, 1, 7, impaired(Some(9.0), Some(-90))),
        (3600.0, m5, 1, 7, impaired(Some(9.0), Some(-90))),
        (3600.0, m24, 4, 9, Effect::Cut),
    ] {
        let now = Impairments::at(&timeline, Duration::from_secs_f64(t));
        assert_eq!(
            now.on(band, id(from), id(to)),
            expected,
            "{t} s, {band} {from} -> {to}"
        );
    }
}

/// The timeline of a scenario with `events` as loading it makes it: nodes 1 and 3 on the ground,
/// node 2 flying (`uas`: no mesh5, 05 A4).
fn loaded(events: &str) -> Timeline {
    let node = |n: u8, x: f64| {
        format!(
            "[[nodes]]\nid = {n}\n\
             trajectory = {{ kind = \"static\", pos = [{x:?}, 0.0], height_m = 1.5 }}\n"
        )
    };
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("scenario.toml");
    std::fs::write(
        &path,
        format!(
            "name = \"test\"\nduration_s = 60\nseed = 1\n[settings]\nnode.mounting = \"ground\"\n\
             {}{}[nodes.settings]\nnode.mounting = \"uas\"\n{}{events}",
            node(1, 0.0),
            node(2, 100.0),
            node(3, 200.0)
        ),
    )
    .expect("the scenario");
    Scenario::load(&path)
        .unwrap_or_else(|e| panic!("{e:?}"))
        .events()
        .clone()
}

#[test]
fn a_link_event_without_a_band_acts_on_the_bands_both_nodes_run() {
    let timeline = loaded(
        "[[events]]\nat_s = 10\nkind = \"link_cut\"\nnodes = [1, 2]\n\
         [[events]]\nat_s = 10\nkind = \"link_cut\"\nnodes = [3, 1]\n\
         [[events]]\nat_s = 10\nkind = \"link_degrade\"\nnodes = [3, 2]\nattenuation_db = 6\n",
    );
    let now = Impairments::at(&timeline, Duration::from_secs(10));
    let none = Effect::Budget(Impairment::NONE);
    let degraded = Effect::Budget(Impairment {
        attenuation: Some(Attenuation::try_from(6.0).expect("above 0")),
        interference: None,
    });
    let (m24, m5) = (Band::Mesh24, Band::Mesh5);
    for (band, from, to, expected) in [
        // Node 2 runs no mesh5 (ADR-107): its links are cut or degraded on mesh24 alone.
        (m24, 1, 2, Effect::Cut),
        (m24, 2, 1, Effect::Cut),
        (m5, 1, 2, none),
        (m5, 2, 1, none),
        (m24, 2, 3, degraded),
        (m24, 3, 2, degraded),
        (m5, 2, 3, none),
        (m5, 3, 2, none),
        // Nodes 1 and 3 run both.
        (m24, 1, 3, Effect::Cut),
        (m5, 1, 3, Effect::Cut),
        (m5, 3, 1, Effect::Cut),
    ] {
        assert_eq!(
            now.on(band, id(from), id(to)),
            expected,
            "{band} {from} -> {to}"
        );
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
