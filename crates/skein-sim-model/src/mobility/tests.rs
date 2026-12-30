// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of tracks and route files: hand calculations and properties.

use std::time::Duration;

use proptest::prelude::*;
use rstest::rstest;
use skein_common::testing::secs;

use super::*;
use crate::geo::{GeoPoint, Point, Position};
use crate::units::{Height, Latitude, Longitude, Meters, Speed};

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

fn close(a: (f64, f64), b: (f64, f64), tolerance: f64) -> bool {
    (a.0 - b.0).abs() <= tolerance && (a.1 - b.1).abs() <= tolerance
}

/// The LineString each wrapping holds, with an altitude at its second position.
const WRAPPED: &str =
    r#"{"type": "LineString", "coordinates": [[12.4964, 41.9028], [12.51, 41.91, 57.0]]}"#;

#[rstest]
#[case::a_line_string(WRAPPED.to_owned())]
#[case::a_feature(format!(
    r#"{{"type": "Feature", "geometry": {WRAPPED}, "properties": {{"name": "convoy"}}}}"#
))]
#[case::a_feature_collection(format!(
    r#"{{"type": "FeatureCollection", "features": [{{"type": "Feature", "geometry": {WRAPPED}, "properties": null}}]}}"#
))]
fn a_route_file_is_one_line_string_however_it_is_wrapped(#[case] text: String) {
    let route = GeoLine::from_geojson(&text).expect(&text);
    // The altitude of the second position is ignored: heights come from the trajectory.
    assert_eq!(
        route.places().collect::<Vec<_>>(),
        [geo(41.9028, 12.4964), geo(41.91, 12.51)]
    );
}

/// A GeoJSON Feature of `geometry`.
fn feature(geometry: &str) -> String {
    format!(r#"{{"type": "Feature", "geometry": {geometry}, "properties": {{}}}}"#)
}

/// A LineString of two positions.
const SHORT_LINE: &str = r#"{"type": "LineString", "coordinates": [[0, 0], [1, 1]]}"#;

#[rstest]
#[case::not_json("not json".to_owned(), "route-not-geojson", "not GeoJSON")]
#[case::a_point(
    r#"{"type": "Point", "coordinates": [0, 0]}"#.to_owned(),
    "route-not-one-line",
    "not one LineString: a Point"
)]
#[case::a_multi_line_string(
    feature(r#"{"type": "MultiLineString", "coordinates": [[[0, 0], [1, 1]]]}"#),
    "route-not-one-line",
    "not one LineString: a MultiLineString"
)]
#[case::a_feature_without_a_geometry(
    feature("null"),
    "route-not-one-line",
    "not one LineString: a Feature without a geometry"
)]
#[case::an_empty_feature_collection(
    r#"{"type": "FeatureCollection", "features": []}"#.to_owned(),
    "route-not-one-line",
    "not one LineString: a FeatureCollection of 0 Features"
)]
#[case::a_feature_collection_of_two_lines(
    format!(
        r#"{{"type": "FeatureCollection", "features": [{}, {}]}}"#,
        feature(SHORT_LINE),
        feature(SHORT_LINE)
    ),
    "route-not-one-line",
    "not one LineString: a FeatureCollection of 2 Features"
)]
#[case::one_position(
    r#"{"type": "LineString", "coordinates": [[0, 0]]}"#.to_owned(),
    "route-too-few-positions",
    "a LineString of 1 position(s): a route has at least 2"
)]
#[case::a_position_of_one_number(
    r#"{"type": "LineString", "coordinates": [[0], [1, 1]]}"#.to_owned(),
    "route-short-position",
    "position 0 (from 0) of 1 number(s): a position has at least 2"
)]
#[case::an_empty_position(
    r#"{"type": "LineString", "coordinates": [[0, 0], []]}"#.to_owned(),
    "route-short-position",
    "position 1 (from 0) of 0 number(s): a position has at least 2"
)]
#[case::a_latitude_off_the_map(
    r#"{"type": "LineString", "coordinates": [[0, 0], [1, 91]]}"#.to_owned(),
    "route-off-the-map",
    "position 1 (from 0)"
)]
#[case::a_longitude_off_the_map(
    r#"{"type": "LineString", "coordinates": [[181, 0], [1, 1]]}"#.to_owned(),
    "route-off-the-map",
    "position 0 (from 0)"
)]
fn a_route_file_that_is_not_one_line_string_is_refused_with_its_reason(
    #[case] text: String,
    #[case] kind: &str,
    #[case] shown: &str,
) {
    let error = GeoLine::from_geojson(&text).expect_err(&text);
    assert_eq!((error.kind(), error.to_string().as_str()), (kind, shown));
}

/// A node standing at (12, −3) at 1.5 m.
fn standing() -> Position {
    Position {
        point: point(12.0, -3.0),
        height: height(1.5),
    }
}

#[rstest]
#[case::at_the_start(0.0)]
#[case::a_second_in(1.0)]
#[case::days_later(1e6)]
fn a_node_standing_still_is_where_it_stands_all_run(#[case] t: f64) {
    assert_eq!(Track::still(standing()).position_at(secs(t)), standing());
}

#[test]
fn a_node_standing_still_has_a_track_that_ends_at_once() {
    assert_eq!(Track::still(standing()).end(), Duration::ZERO);
}

/// 300 m east, then 400 m north.
fn corner() -> RoutePath {
    path(&[(0.0, 0.0), (300.0, 0.0), (300.0, 400.0)])
}

/// [`corner`] at 36 km/h (10 m/s) from 5 s: at the corner at 35 s, at the end at 75 s.
fn by_hand() -> Track {
    Track::along(&corner(), height(1.5), kmh(36.0), secs(5.0))
}

#[test]
fn a_route_by_hand() {
    assert_eq!(corner().length().get(), 700.0);
    let track = by_hand();
    let times: Vec<f64> = track
        .waypoints()
        .iter()
        .map(|w| w.at.as_secs_f64())
        .collect();
    assert_eq!(times, [5.0, 35.0, 75.0]);
    assert_eq!(track.end(), secs(75.0));
}

#[rstest]
#[case::before_it_leaves(0.0, (0.0, 0.0))]
#[case::as_it_leaves(5.0, (0.0, 0.0))]
#[case::halfway_east(20.0, (150.0, 0.0))]
#[case::at_the_corner(35.0, (300.0, 0.0))]
#[case::halfway_north(55.0, (300.0, 200.0))]
#[case::at_the_end(75.0, (300.0, 400.0))]
#[case::long_after_the_end(1000.0, (300.0, 400.0))]
fn a_route_by_hand_at_each_time(#[case] t: f64, #[case] expected: (f64, f64)) {
    let at = by_hand().position_at(secs(t));
    assert!(close(xy(at), expected, 1e-9), "{at}");
    assert_eq!(at.height, height(1.5));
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
