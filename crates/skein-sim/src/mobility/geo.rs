// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Places on the map and the scenario's local frame (ADR-103).
//!
//! The local frame is the plane tangent to the WGS84 ellipsoid at the scenario's `geo_origin`:
//! x metres east, y metres north, as GeographicLib's `LocalCartesian` gives them. A place goes to
//! Earth-centred coordinates on the ellipsoid (height 0), then to east, north and up at the origin;
//! the up part, the Earth's curvature (8 m at 10 km), is dropped, as the propagation model has
//! flat ground (ADR-101). The east and north parts shrink by about d³/6R² against the distance d
//! on the ground: under 1 cm within 10 km of the origin, about 4 m at 100 km.

use serde::Deserialize;

use crate::scenario::{Latitude, Longitude, Meters, Point};

/// WGS84's semi-major axis, metres (NIMA TR8350.2, table 3.1).
const SEMI_MAJOR_AXIS: f64 = 6_378_137.0;
/// WGS84's flattening (NIMA TR8350.2, table 3.1).
const FLATTENING: f64 = 1.0 / 298.257_223_563;
/// WGS84's first eccentricity squared, e² = f(2 − f).
const ECCENTRICITY_SQUARED: f64 = FLATTENING * (2.0 - FLATTENING);

/// A place on the WGS84 ellipsoid. In a scenario: `{ lat_deg = …, lon_deg = … }`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GeoPoint {
    /// Latitude.
    #[serde(rename = "lat_deg")]
    pub lat: Latitude,
    /// Longitude.
    #[serde(rename = "lon_deg")]
    pub lon: Longitude,
}

/// The scenario's local frame, anchored at its `geo_origin`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalFrame {
    origin: GeoPoint,
    /// The origin in Earth-centred coordinates, metres.
    centre: [f64; 3],
    /// sin and cos of the origin's latitude and longitude: the rotation to east, north, up.
    sin_lat: f64,
    cos_lat: f64,
    sin_lon: f64,
    cos_lon: f64,
}

impl LocalFrame {
    /// The frame whose (0, 0) is `origin`.
    #[must_use]
    pub fn new(origin: GeoPoint) -> Self {
        let (sin_lat, cos_lat) = origin.lat.get().to_radians().sin_cos();
        let (sin_lon, cos_lon) = origin.lon.get().to_radians().sin_cos();
        Self {
            origin,
            centre: earth_centred(origin),
            sin_lat,
            cos_lat,
            sin_lon,
            cos_lon,
        }
    }

    /// The place at (0, 0).
    #[must_use]
    pub const fn origin(&self) -> GeoPoint {
        self.origin
    }

    /// Where `place` is in the frame: metres east and north of the origin.
    ///
    /// # Panics
    /// Never: a place on the ellipsoid is within twice its radius of the origin.
    #[must_use]
    pub fn place(&self, place: GeoPoint) -> Point {
        let [x, y, z] = earth_centred(place);
        let [dx, dy, dz] = [x - self.centre[0], y - self.centre[1], z - self.centre[2]];
        let east = -self.sin_lon * dx + self.cos_lon * dy;
        let north = -self.sin_lat * self.cos_lon * dx - self.sin_lat * self.sin_lon * dy
            + self.cos_lat * dz;
        #[expect(
            clippy::expect_used,
            reason = "within twice the Earth's radius of the origin: finite"
        )]
        let metres = |v: f64| Meters::try_from(v).expect("a finite coordinate");
        Point {
            x: metres(east),
            y: metres(north),
        }
    }
}

/// A place on the ellipsoid (height 0) in Earth-centred, Earth-fixed coordinates, metres.
fn earth_centred(place: GeoPoint) -> [f64; 3] {
    let (sin_lat, cos_lat) = place.lat.get().to_radians().sin_cos();
    let (sin_lon, cos_lon) = place.lon.get().to_radians().sin_cos();
    // The prime vertical radius of curvature; 1 − e² sin² φ is at least 1 − e² > 0.
    let normal = SEMI_MAJOR_AXIS / (1.0 - ECCENTRICITY_SQUARED * sin_lat * sin_lat).sqrt();
    [
        normal * cos_lat * cos_lon,
        normal * cos_lat * sin_lon,
        normal * (1.0 - ECCENTRICITY_SQUARED) * sin_lat,
    ]
}
