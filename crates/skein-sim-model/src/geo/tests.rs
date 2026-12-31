// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of points and the local frame: hand calculations and GeographicLib's vectors
//! (`tools/local-frame-reference`).

use rstest::rstest;
use serde_json::Value as Json;

use super::*;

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

fn xy(position: Position) -> (f64, f64) {
    (position.point.x.get(), position.point.y.get())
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
fn a_step_beyond_any_finite_coordinate_is_none() {
    let spacing = Spacing::constant(150.0);
    assert_eq!(
        Point::ORIGIN.stepped(2, 1, spacing),
        Some(Point::from([
            Meters::constant(300.0),
            Meters::constant(150.0)
        ]))
    );
    let far = Point::from([Meters::constant(1e308), Meters::constant(0.0)]);
    assert_eq!(
        far.stepped(0, 100, Spacing::constant(1e306)).map(|p| p.x),
        Some(far.x)
    );
    assert_eq!(far.stepped(1, 0, Spacing::constant(1e308)), None);
}

#[rstest]
#[case::the_origin((0.0, 0.0), "(0, 0)")]
#[case::whole_metres((150.0, -300.0), "(150, -300)")]
#[case::rounded_to_the_centimetre((926.961_962, 453.678_629), "(926.96, 453.68)")]
#[case::without_a_trailing_zero((262.471_733, 422.095_313), "(262.47, 422.1)")]
#[case::a_millimetre_below_zero((-0.001, 12.5), "(0, 12.5)")]
fn points_show_to_the_centimetre_without_trailing_zeros(
    #[case] (x, y): (f64, f64),
    #[case] shown: &str,
) {
    let point = Point {
        x: Meters::try_from(x).expect("metres"),
        y: Meters::try_from(y).expect("metres"),
    };
    assert_eq!(point.to_string(), shown);
}

impl Point {
    /// The local frame's (0, 0).
    pub(crate) const ORIGIN: Self = Self {
        x: Meters::constant(0.0),
        y: Meters::constant(0.0),
    };
}
