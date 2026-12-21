// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of tracks, route files and the local frame: hand calculations, GeographicLib's vectors
//! (`tools/local-frame-reference`) and properties.

use std::time::Duration;

use proptest::prelude::*;
use serde_json::Value as Json;

use super::*;
use crate::scenario::{Height, Latitude, Longitude, Meters, Point, Position, Speed};

const VECTORS: &str = include_str!("../../tests/fixtures/local-frame-v1.json");

fn geo(lat: f64, lon: f64) -> GeoPoint {
    GeoPoint {
        lat: Latitude::try_from(lat).expect("latitude"),
        lon: Longitude::try_from(lon).expect("longitude"),
    }
}

fn point(x: f64, y: f64) -> Point {
    Point {
        x: Meters::try_from(x).expect("metres"),
        y: Meters::try_from(y).expect("metres"),
    }
}

fn height(h: f64) -> Height {
    Height::try_from(h).expect("height")
}

fn kmh(v: f64) -> Speed {
    Speed::try_from(v).expect("speed")
}

fn path(points: &[(f64, f64)]) -> RoutePath {
    RoutePath::from_points(points.iter().map(|&(x, y)| point(x, y)).collect()).expect("2 points")
}

fn xy(position: Position) -> (f64, f64) {
    (position.point.x.get(), position.point.y.get())
}

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

fn close(a: (f64, f64), b: (f64, f64), tolerance: f64) -> bool {
    (a.0 - b.0).abs() <= tolerance && (a.1 - b.1).abs() <= tolerance
}

#[test]
fn places_match_geographiclib_in_every_case() {
    let json: Json = serde_json::from_str(VECTORS).expect("fixture is JSON");
    let cases = json["cases"].as_array().expect("cases");
    assert!(cases.len() >= 6, "the fixture has its cases");
    let number = |v: &Json, key: &str| v[key].as_f64().expect(key);
    for case in cases {
        let origin = &case["origin"];
        let frame = LocalFrame::new(geo(number(origin, "latDeg"), number(origin, "lonDeg")));
        for place in case["places"].as_array().expect("places") {
            let got = xy(Position {
                point: frame.place(geo(number(place, "latDeg"), number(place, "lonDeg"))),
                height: height(0.0),
            });
            let expected = (number(place, "eastM"), number(place, "northM"));
            assert!(
                close(got, expected, 1e-6),
                "{} {place}: {got:?}",
                case["name"]
            );
        }
    }
}

#[test]
fn a_thousandth_of_a_degree_at_the_equator_by_hand() {
    // WGS84 at the equator: the meridian's radius of curvature a(1 − e²) = 6 335 439.3 m and the
    // equator's a = 6 378 137 m, times 0.001° in radians: 110.574 m north, 111.319 m east.
    let frame = LocalFrame::new(geo(0.0, 0.0));
    let north = frame.place(geo(0.001, 0.0));
    let east = frame.place(geo(0.0, 0.001));
    assert!((north.y.get() - 110.574).abs() < 1e-3, "{north}");
    assert!((east.x.get() - 111.319).abs() < 1e-3, "{east}");
    assert_eq!(frame.place(geo(0.0, 0.0)), point(0.0, 0.0));
}

#[test]
fn a_route_file_is_one_line_string_however_it_is_wrapped() {
    let line =
        r#"{"type": "LineString", "coordinates": [[12.4964, 41.9028], [12.51, 41.91, 57.0]]}"#;
    for text in [
        line.to_owned(),
        format!(r#"{{"type": "Feature", "geometry": {line}, "properties": {{"name": "convoy"}}}}"#),
        format!(
            r#"{{"type": "FeatureCollection", "features": [{{"type": "Feature", "geometry": {line}, "properties": null}}]}}"#
        ),
    ] {
        let route = GeoLine::from_geojson(&text).expect(&text);
        // The altitude of the second position is ignored: heights come from the trajectory.
        assert_eq!(
            route.places().collect::<Vec<_>>(),
            [geo(41.9028, 12.4964), geo(41.91, 12.51)],
            "{text}"
        );
    }
}

#[test]
fn a_route_file_that_is_not_one_line_string_is_refused_with_its_reason() {
    let feature = |geometry: &str| {
        format!(r#"{{"type": "Feature", "geometry": {geometry}, "properties": {{}}}}"#)
    };
    let line = r#"{"type": "LineString", "coordinates": [[0, 0], [1, 1]]}"#;
    for (text, kind, shown) in [
        ("not json".to_owned(), "route-not-geojson", "not GeoJSON"),
        (
            r#"{"type": "Point", "coordinates": [0, 0]}"#.to_owned(),
            "route-not-one-line",
            "not one LineString: a Point",
        ),
        (
            feature(r#"{"type": "MultiLineString", "coordinates": [[[0, 0], [1, 1]]]}"#),
            "route-not-one-line",
            "not one LineString: a MultiLineString",
        ),
        (
            feature("null"),
            "route-not-one-line",
            "not one LineString: a Feature without a geometry",
        ),
        (
            r#"{"type": "FeatureCollection", "features": []}"#.to_owned(),
            "route-not-one-line",
            "not one LineString: a FeatureCollection of 0 Features",
        ),
        (
            format!(
                r#"{{"type": "FeatureCollection", "features": [{}, {}]}}"#,
                feature(line),
                feature(line)
            ),
            "route-not-one-line",
            "not one LineString: a FeatureCollection of 2 Features",
        ),
        (
            r#"{"type": "LineString", "coordinates": [[0, 0]]}"#.to_owned(),
            "route-too-few-positions",
            "a LineString of 1 position(s): a route has at least 2",
        ),
        (
            r#"{"type": "LineString", "coordinates": [[0, 0], [1, 91]]}"#.to_owned(),
            "route-off-the-map",
            "position 1 (from 0)",
        ),
        (
            r#"{"type": "LineString", "coordinates": [[181, 0], [1, 1]]}"#.to_owned(),
            "route-off-the-map",
            "position 0 (from 0)",
        ),
    ] {
        let error = GeoLine::from_geojson(&text).expect_err(&text);
        assert_eq!(
            (error.kind(), error.to_string().as_str()),
            (kind, shown),
            "{text}"
        );
    }
}

#[test]
fn a_node_standing_still_is_where_it_stands_all_run() {
    let at = Position {
        point: point(12.0, -3.0),
        height: height(1.5),
    };
    let track = Track::still(at);
    for t in [0.0, 1.0, 1e6] {
        assert_eq!(track.position_at(secs(t)), at, "{t} s");
    }
    assert_eq!(track.end(), Duration::ZERO);
}

#[test]
fn a_route_by_hand() {
    // 300 m east, then 400 m north, at 36 km/h (10 m/s) from 5 s: at the corner at 35 s, at the
    // end at 75 s.
    let route = path(&[(0.0, 0.0), (300.0, 0.0), (300.0, 400.0)]);
    assert_eq!(route.length().get(), 700.0);
    let track = Track::along(&route, height(1.5), kmh(36.0), secs(5.0));
    let times: Vec<f64> = track
        .waypoints()
        .iter()
        .map(|w| w.at.as_secs_f64())
        .collect();
    assert_eq!(times, [5.0, 35.0, 75.0]);
    for (t, expected) in [
        (0.0, (0.0, 0.0)),
        (5.0, (0.0, 0.0)),
        (20.0, (150.0, 0.0)),
        (35.0, (300.0, 0.0)),
        (55.0, (300.0, 200.0)),
        (75.0, (300.0, 400.0)),
        (1000.0, (300.0, 400.0)),
    ] {
        let at = track.position_at(secs(t));
        assert!(close(xy(at), expected, 1e-9), "{t} s: {at}");
        assert_eq!(at.height, height(1.5), "{t} s");
    }
    assert_eq!(track.end(), secs(75.0));
}

#[test]
fn repeated_points_cost_no_time() {
    let route = path(&[(0.0, 0.0), (0.0, 0.0), (100.0, 0.0), (100.0, 0.0)]);
    let track = Track::along(&route, height(2.0), kmh(36.0), Duration::ZERO);
    let times: Vec<f64> = track
        .waypoints()
        .iter()
        .map(|w| w.at.as_secs_f64())
        .collect();
    assert_eq!(times, [0.0, 10.0]);
    assert!(close(xy(track.position_at(secs(5.0))), (50.0, 0.0), 1e-9));
}

#[test]
fn a_route_too_slow_to_end_in_any_run_ends_at_the_longest_duration() {
    // 1 m at 1e-300 km/h would take 3.6e297 s: the time saturates at Duration::MAX (5.8e11 years),
    // and the node creeps along at that pace.
    let track = Track::along(
        &path(&[(0.0, 0.0), (1.0, 0.0)]),
        height(0.0),
        kmh(1e-300),
        Duration::ZERO,
    );
    assert_eq!(track.end(), Duration::MAX);
    let (x, y) = xy(track.position_at(secs(1e9)));
    assert!(x > 0.0 && x < 1e-9 && y == 0.0, "{x}, {y}");
}

prop_compose! {
    fn routes()(points in prop::collection::vec((-5_000.0_f64..5_000.0, -5_000.0_f64..5_000.0), 2..8))
        -> RoutePath {
        path(&points)
    }
}

proptest! {
    #[test]
    fn a_node_never_drives_faster_than_its_route_speed(
        route in routes(),
        speed in 0.5_f64..150.0,
        start in 0.0_f64..100.0,
        a in 0.0_f64..2_000.0,
        b in 0.0_f64..2_000.0,
    ) {
        let track = Track::along(&route, height(1.5), kmh(speed), secs(start));
        let (t1, t2) = (a.min(b), a.max(b));
        let (p1, p2) = (xy(track.position_at(secs(t1))), xy(track.position_at(secs(t2))));
        let covered = (p2.0 - p1.0).hypot(p2.1 - p1.1);
        prop_assert!(covered <= speed / 3.6 * (t2 - t1) + 1e-6, "{covered} m in {} s", t2 - t1);
    }

    #[test]
    fn a_node_waits_at_the_start_and_stops_at_the_end_of_its_route(
        route in routes(),
        speed in 0.5_f64..150.0,
        start in 0.0_f64..100.0,
    ) {
        let track = Track::along(&route, height(1.5), kmh(speed), secs(start));
        let points: Vec<Point> = route.points().collect();
        let first = xy(Position { point: points[0], height: height(0.0) });
        let last = xy(Position { point: *points.last().expect("2 points"), height: height(0.0) });
        prop_assert_eq!(xy(track.position_at(Duration::ZERO)), first);
        prop_assert_eq!(xy(track.position_at(secs(start))), first);
        let end = start + route.length().get() / (speed / 3.6);
        prop_assert!((track.end().as_secs_f64() - end).abs() < 1e-6, "{:?} vs {end}", track.end());
        prop_assert_eq!(xy(track.position_at(track.end())), last);
        prop_assert_eq!(xy(track.position_at(track.end().saturating_add(secs(1.0)))), last);
        prop_assert!(track.waypoints().windows(2).all(|w| w[0].at < w[1].at));
    }
}
