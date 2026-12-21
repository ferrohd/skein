// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of random waypoint and random placement: the independent reference's vectors
//! (`tools/mobility-reference`), properties, and what the literature says the model does.

use std::time::Duration;

use proptest::prelude::*;
use serde_json::Value as Json;
use skein_common::config::NodeId;

use super::*;
use crate::random::Purpose;
use crate::scenario::{Area, Height, Interval, Meters, Point, Seed, Speed};

const VECTORS: &str = include_str!("../../../tests/fixtures/mobility-v1.json");

fn point(x: f64, y: f64) -> Point {
    Point {
        x: Meters::try_from(x).expect("metres"),
        y: Meters::try_from(y).expect("metres"),
    }
}

fn area(min: (f64, f64), max: (f64, f64)) -> Area {
    Area::new(point(min.0, min.1), point(max.0, max.1)).expect("an area")
}

fn model(area: Area, kmh: (f64, f64), pause: (f64, f64)) -> RandomWaypoint {
    let speed = |v: f64| Speed::try_from(v).expect("speed");
    let secs = |s: f64| Duration::try_from_secs_f64(s).expect("seconds");
    RandomWaypoint {
        area,
        speed: Interval::try_from([speed(kmh.0), speed(kmh.1)]).expect("interval"),
        pause: Interval::try_from([secs(pause.0), secs(pause.1)]).expect("interval"),
    }
}

fn start(x: f64, y: f64) -> Position {
    Position {
        point: point(x, y),
        height: Height::try_from(1.5).expect("height"),
    }
}

fn stream(seed: u64, node: u8) -> Stream {
    let node = NodeId::new(node).expect("a node ID");
    Stream::new(Seed::from(seed), Purpose::Mobility(node))
}

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

fn xy(p: Position) -> (f64, f64) {
    (p.point.x.get(), p.point.y.get())
}

fn pair(v: &Json) -> (f64, f64) {
    (v[0].as_f64().expect("x"), v[1].as_f64().expect("y"))
}

#[test]
fn every_walk_matches_the_reference() {
    let json: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    assert_eq!(json["algorithm"], "sim-rng-v1");
    let walks = json["walks"].as_array().expect("walks");
    assert!(walks.len() >= 4, "the fixture has its cases");
    for case in walks {
        let name = &case["name"];
        let (x, y) = pair(&case["start"]);
        let model = model(
            area(pair(&case["area"][0]), pair(&case["area"][1])),
            pair(&case["speedKmh"]),
            pair(&case["pauseS"]),
        );
        let node = u8::try_from(case["node"].as_u64().expect("node")).expect("a node ID");
        let until = secs(case["untilS"].as_f64().expect("until"));
        let track = walk(
            start(x, y),
            &model,
            stream(case["seed"].as_u64().expect("seed"), node),
            until,
        )
        .expect("a walk");
        let expected = case["waypoints"].as_array().expect("waypoints");
        assert_eq!(track.waypoints().len(), expected.len(), "{name}");
        for (got, want) in track.waypoints().iter().zip(expected) {
            let ns = u128::from(want[0].as_u64().expect("nanoseconds"));
            assert_eq!(got.at.as_nanos(), ns, "{name}: the times are exact");
            let (gx, gy) = xy(got.position);
            let (wx, wy) = (want[1].as_f64().expect("x"), want[2].as_f64().expect("y"));
            // The fixture's decimals parse back to within an ulp.
            assert!(
                (gx - wx).abs() < 1e-9 && (gy - wy).abs() < 1e-9,
                "{name}: {got:?}"
            );
        }
    }
}

#[test]
fn every_random_place_matches_the_reference() {
    let json: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    for case in json["placements"].as_array().expect("placements") {
        let area = area(pair(&case["area"][0]), pair(&case["area"][1]));
        let node = NodeId::new(u8::try_from(case["node"].as_u64().expect("node")).expect("byte"))
            .expect("a node ID");
        let seed = Seed::from(case["seed"].as_u64().expect("seed"));
        let place = random_place(&area, Height::try_from(1.5).expect("height"), seed, node);
        let (wx, wy) = pair(&case["point"]);
        let (gx, gy) = xy(place);
        assert!(
            (gx - wx).abs() < 1e-9 && (gy - wy).abs() < 1e-9,
            "{case}: {place}"
        );
    }
}

#[test]
fn times_round_to_the_nearest_nanosecond_and_ties_to_even() {
    // As tools/mobility-reference checks: 1/1024 s is exactly 976 562.5 ns, 3/1024 s 2 929 687.5.
    for (s, ns) in [
        (0.999e-9, 1),
        (1.0 / 1024.0, 976_562),
        (3.0 / 1024.0, 2_929_688),
    ] {
        assert_eq!(super::super::track::seconds(s).as_nanos(), ns, "{s} s");
    }
}

#[test]
fn a_walk_needing_more_than_the_trip_limit_is_refused() {
    // 1 m × 1 m at 150 km/h without pauses: a trip is 0.52 m on average, 12.5 ms.
    let fast = model(area((0.0, 0.0), (1.0, 1.0)), (150.0, 150.0), (0.0, 0.0));
    assert!(walk(start(0.5, 0.5), &fast, stream(1, 1), secs(60.0)).is_ok());
    assert_eq!(
        walk(start(0.5, 0.5), &fast, stream(1, 1), secs(3_600.0)),
        Err(TooManyTrips)
    );
}

#[test]
fn destinations_are_uniform_and_the_average_speed_is_yoon_liu_and_nobles() {
    // 10^7 s at 3–6 km/h without pauses in 1 km²: about 24 000 trips. A quarter of the destinations
    // fall in each quadrant, and the time-averaged speed is (6 − 3) / ln(6 / 3) = 4.328 km/h, not
    // the interval's middle, 4.5 (Yoon, Liu & Noble 2003).
    let walkers = model(area((0.0, 0.0), (1000.0, 1000.0)), (3.0, 6.0), (0.0, 0.0));
    let track = walk(start(500.0, 500.0), &walkers, stream(7, 3), secs(1e7)).expect("a walk");
    let points: Vec<(f64, f64)> = track.waypoints().iter().map(|w| xy(w.position)).collect();
    let trips = points.len() - 1;
    assert!(trips > 20_000, "{trips} trips");
    let mut quadrants = [0_usize; 4];
    for &(x, y) in &points[1..] {
        quadrants[usize::from(x >= 500.0) + 2 * usize::from(y >= 500.0)] += 1;
    }
    let count = |n: usize| f64::from(u32::try_from(n).expect("a count"));
    for (q, &n) in quadrants.iter().enumerate() {
        let share = count(n) / count(trips);
        assert!((share - 0.25).abs() < 0.015, "quadrant {q}: {share}");
    }
    let metres: f64 = points
        .windows(2)
        .map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt())
        .sum();
    let kmh = metres / track.end().as_secs_f64() * 3.6;
    let yoon = 3.0 / 2_f64.ln();
    assert!((kmh / yoon - 1.0).abs() < 0.015, "{kmh} km/h vs {yoon}");
}

prop_compose! {
    fn models()(
        x in -2_000.0_f64..2_000.0,
        y in -2_000.0_f64..2_000.0,
        width in 1.0_f64..3_000.0,
        depth in 1.0_f64..3_000.0,
        v in 0.5_f64..150.0,
        dv in 0.0_f64..50.0,
        p in 0.0_f64..60.0,
        dp in 0.0_f64..60.0,
    ) -> RandomWaypoint {
        model(area((x, y), (x + width, y + depth)), (v, v + dv), (p, p + dp))
    }
}

proptest! {
    #[test]
    fn a_walk_keeps_to_its_area_speeds_and_pauses_until_the_run_ends(
        model in models(),
        from in (-5_000.0_f64..5_000.0, -5_000.0_f64..5_000.0),
        seed in any::<u64>(),
        node in 1_u8..=254,
        until in 1.0_f64..3_600.0,
    ) {
        let track = walk(start(from.0, from.1), &model, stream(seed, node), secs(until))
            .expect("a walk");
        prop_assert_eq!(&track, &walk(start(from.0, from.1), &model, stream(seed, node), secs(until))
            .expect("a walk"));
        let waypoints = track.waypoints();
        prop_assert_eq!(xy(waypoints[0].position), from);
        prop_assert!(track.end() >= secs(until));
        for w in &waypoints[1..] {
            prop_assert!(model.area.contains(w.position.point), "{w:?} outside {}", model.area);
            prop_assert_eq!(w.position.height, waypoints[0].position.height);
        }
        let (low, high) = (model.speed.low().get(), model.speed.high().get());
        let (pause_low, pause_high) = (model.pause.low(), model.pause.high());
        for pair in waypoints.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let dt = b.at.saturating_sub(a.at);
            if a.position == b.position {
                // A pause, to the nanosecond.
                let ns = Duration::from_nanos(1);
                prop_assert!(dt.saturating_add(ns) >= pause_low && dt <= pause_high.saturating_add(ns), "{dt:?}");
            } else if dt > Duration::from_micros(1) {
                // A trip: its time is rounded to the nanosecond.
                let (ax, ay) = xy(a.position);
                let (bx, by) = xy(b.position);
                let kmh = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt() / dt.as_secs_f64() * 3.6;
                prop_assert!(kmh >= low * (1.0 - 1e-6) && kmh <= high * (1.0 + 1e-6), "{kmh} km/h");
            }
        }
    }
}
