// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Places on the map and in the scenario's local frame (ADR-103): points and areas of the frame,
//! and where a node's antenna is, a point and a height above ground.
//!
//! The local frame is the plane tangent to the WGS84 ellipsoid at the scenario's `geo_origin`:
//! x metres east, y metres north, as GeographicLib's `LocalCartesian` gives them. A place goes to
//! Earth-centred coordinates on the ellipsoid (height 0), then to east, north and up at the origin;
//! the up part, the Earth's curvature (8 m at 10 km), is dropped, as the propagation model has
//! flat ground (ADR-101). The east and north parts shrink by about d³/6R² against the distance d
//! on the ground: under 1 cm within 10 km of the origin, about 4 m at 100 km.

use std::fmt;

use serde::Deserialize;
use thiserror::Error;

use crate::units::{Height, Latitude, Longitude, Meters, Spacing};

/// WGS84's semi-major axis, metres (NIMA TR8350.2, table 3.1).
const SEMI_MAJOR_AXIS: f64 = 6_378_137.0;
/// WGS84's flattening (NIMA TR8350.2, table 3.1).
const FLATTENING: f64 = 1.0 / 298.257_223_563;
/// WGS84's first eccentricity squared, e² = f(2 − f).
const ECCENTRICITY_SQUARED: f64 = FLATTENING * (2.0 - FLATTENING);
/// The shortest side of an area, metres (ADR-104): the link budget's reference distance (ADR-101),
/// within which moving changes no link.
const MIN_AREA_SIDE: f64 = 1.0;

/// A place on the WGS84 ellipsoid. In a scenario: `{ lat_deg = …, lon_deg = … }`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct GeoPoint {
    /// Latitude.
    #[serde(rename = "lat_deg")]
    pub(crate) lat: Latitude,
    /// Longitude.
    #[serde(rename = "lon_deg")]
    pub(crate) lon: Longitude,
}

/// The scenario's local frame, anchored at its `geo_origin`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LocalFrame {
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
    pub(crate) fn new(origin: GeoPoint) -> Self {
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

    /// Where `place` is in the frame: metres east and north of the origin.
    ///
    /// # Panics
    /// Never: a place on the ellipsoid is within twice its radius of the origin.
    #[must_use]
    pub(crate) fn place(&self, place: GeoPoint) -> Point {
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

/// A point in the scenario's local frame (metres: x east, y north). TOML: `[x, y]`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(from = "[Meters; 2]")]
pub(crate) struct Point {
    /// East.
    pub(crate) x: Meters,
    /// North.
    pub(crate) y: Meters,
}

impl Point {
    /// The local frame's (0, 0).
    #[cfg(test)]
    pub(crate) const ORIGIN: Self = Self {
        x: Meters::constant(0.0),
        y: Meters::constant(0.0),
    };

    /// The point `east` steps of `spacing` east and `north` steps north of `self`; `None` beyond any
    /// finite coordinate. Rounding is monotonic, so when the farthest steps are finite, so is every
    /// nearer one.
    pub(crate) fn stepped(self, east: u32, north: u32, spacing: Spacing) -> Option<Self> {
        let step =
            |c: Meters, n: u32| Meters::try_from(c.get() + f64::from(n) * spacing.get()).ok();
        Some(Self {
            x: step(self.x, east)?,
            y: step(self.y, north)?,
        })
    }
}

impl From<[Meters; 2]> for Point {
    fn from([x, y]: [Meters; 2]) -> Self {
        Self { x, y }
    }
}

impl fmt::Display for Point {
    /// To the centimetre, without trailing zeros: "(926.96, 453.68)", "(150, 0)".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let metres = |v: f64| {
            let text = format!("{v:.2}");
            let text = text.trim_end_matches('0').trim_end_matches('.');
            // -0.001 rounds to "-0.00": the sign of nothing.
            if text == "-0" {
                "0".to_owned()
            } else {
                text.to_owned()
            }
        };
        write!(f, "({}, {})", metres(self.x.get()), metres(self.y.get()))
    }
}

/// A rectangle of the local frame, sides along its axes, each at least 1 m (ADR-104). TOML:
/// `{ min = [x, y], max = [x, y] }`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "RawArea")]
pub(crate) struct Area {
    min: Point,
    max: Point,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawArea {
    min: Point,
    max: Point,
}

/// An area with a side shorter than 1 m, or its corners swapped.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error(
    "an area's max is at least {MIN_AREA_SIDE} m east and north of its min, got {min} to {max}"
)]
pub(crate) struct AreaError {
    min: Point,
    max: Point,
}

impl TryFrom<RawArea> for Area {
    type Error = AreaError;

    fn try_from(RawArea { min, max }: RawArea) -> Result<Self, Self::Error> {
        Self::new(min, max)
    }
}

impl Area {
    /// The area from `min` to `max`.
    ///
    /// # Errors
    /// [`AreaError`] when `max` is less than 1 m east or north of `min`.
    pub(crate) fn new(min: Point, max: Point) -> Result<Self, AreaError> {
        let side = |a: Meters, b: Meters| b.get() - a.get() >= MIN_AREA_SIDE;
        if side(min.x, max.x) && side(min.y, max.y) {
            Ok(Self { min, max })
        } else {
            Err(AreaError { min, max })
        }
    }

    /// The point a fraction `east` of the way across and `north` of the way up.
    pub(crate) fn at(&self, east: f64, north: f64) -> Point {
        Point {
            x: self.min.x.lerp(self.max.x, east),
            y: self.min.y.lerp(self.max.y, north),
        }
    }

    /// Whether `point` is in it, edges included.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn contains(&self, point: Point) -> bool {
        (self.min.x.get()..=self.max.x.get()).contains(&point.x.get())
            && (self.min.y.get()..=self.max.y.get()).contains(&point.y.get())
    }
}

impl fmt::Display for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}–{}", self.min, self.max)
    }
}

/// Where a node stands: a point and the antenna's height above ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Position {
    /// The point in the scenario's frame.
    pub(crate) point: Point,
    /// Antenna height above ground.
    pub(crate) height: Height,
}

impl Position {
    /// The position a `fraction` (0–1) of the way from `self` to `to`, on the straight line.
    #[must_use]
    pub(crate) fn lerp(self, to: Self, fraction: f64) -> Self {
        Self {
            point: Point {
                x: self.point.x.lerp(to.point.x, fraction),
                y: self.point.y.lerp(to.point.y, fraction),
            },
            height: self.height.lerp(to.height, fraction),
        }
    }
}

impl fmt::Display for Position {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.point, self.height)
    }
}

#[cfg(test)]
mod tests;
