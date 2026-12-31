// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Route files (08 §2.4, ADR-103): one GeoJSON LineString (RFC 7946), as a bare geometry, a
//! Feature or a FeatureCollection of one Feature. Its positions are longitude and latitude on
//! WGS84; a third number, an altitude above the ellipsoid, is ignored: the antenna's height is
//! the trajectory's `height_m`, over flat ground. GeoJSON's types stay in this module.

use std::fmt;
use std::io;
use std::str::FromStr as _;

use geojson::{GeoJson, GeometryValue};
use skein_common::non_empty::NonEmpty;
use thiserror::Error;

use crate::geo::{GeoPoint, LocalFrame, Point};
use crate::units::{Distance, Latitude, Longitude, RealError};

/// Why a route file is not a route.
#[derive(Debug, Error)]
pub(crate) enum RouteError {
    /// The file cannot be read.
    #[error(transparent)]
    Read(io::Error),
    /// The text is not GeoJSON.
    #[error("not GeoJSON")]
    GeoJson(#[source] NotGeoJson),
    /// GeoJSON, but not one LineString.
    #[error("not one LineString: {0}")]
    NotOneLine(Shape),
    /// A LineString with fewer than two positions (RFC 7946 §3.1.4 asks for two or more).
    #[error("a LineString of {0} position(s): a route has at least 2")]
    TooFewPositions(usize),
    /// A position of fewer than two numbers (RFC 7946 §3.1.1 asks for two or more).
    #[error("position {index} (from 0) of {len} number(s): a position has at least 2")]
    ShortPosition {
        /// Which position.
        index: usize,
        /// How many numbers it has.
        len: usize,
    },
    /// A position off the map.
    #[error("position {index} (from 0)")]
    OffTheMap {
        /// Which position.
        index: usize,
        /// The coordinate out of range.
        #[source]
        source: RealError,
    },
}

impl RouteError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Read(_) => "route-file-unreadable",
            Self::GeoJson(_) => "route-not-geojson",
            Self::NotOneLine(_) => "route-not-one-line",
            Self::TooFewPositions(_) => "route-too-few-positions",
            Self::ShortPosition { .. } => "route-short-position",
            Self::OffTheMap { .. } => "route-off-the-map",
        }
    }
}

/// The GeoJSON parser's reason, kept behind Skein's error type.
#[derive(Debug, Error)]
#[error(transparent)]
pub(crate) struct NotGeoJson(geojson::Error);

/// What a route file holds instead of one LineString.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// Another geometry, by its GeoJSON type.
    Geometry(&'static str),
    /// A Feature without a geometry.
    NoGeometry,
    /// A FeatureCollection of this many Features.
    Features(usize),
}

impl fmt::Display for Shape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Geometry(name) => write!(f, "a {name}"),
            Self::NoGeometry => f.write_str("a Feature without a geometry"),
            Self::Features(n) => write!(f, "a FeatureCollection of {n} Features"),
        }
    }
}

/// A route on the map: two or more places.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GeoLine {
    start: GeoPoint,
    rest: NonEmpty<GeoPoint>,
}

impl GeoLine {
    /// Reads a route file's text.
    ///
    /// # Errors
    /// [`RouteError`] when the text is not GeoJSON, not one LineString, has fewer than two
    /// positions, a position of fewer than two numbers, or a position off the map.
    pub(crate) fn from_geojson(text: &str) -> Result<Self, RouteError> {
        let geometry =
            match GeoJson::from_str(text).map_err(|e| RouteError::GeoJson(NotGeoJson(e)))? {
                GeoJson::Geometry(geometry) => Some(geometry),
                GeoJson::Feature(feature) => feature.geometry,
                GeoJson::FeatureCollection(collection) => {
                    let count = collection.features.len();
                    let mut features = collection.features.into_iter();
                    match (features.next(), features.next()) {
                        (Some(feature), None) => feature.geometry,
                        _ => return Err(RouteError::NotOneLine(Shape::Features(count))),
                    }
                }
            };
        let positions = match geometry.map(|g| g.value) {
            Some(GeometryValue::LineString { coordinates }) => coordinates,
            Some(other) => return Err(RouteError::NotOneLine(Shape::Geometry(other.type_name()))),
            None => return Err(RouteError::NotOneLine(Shape::NoGeometry)),
        };
        let count = positions.len();
        let mut places = positions.iter().enumerate().map(|(index, position)| {
            // geojson 1.0.0 counts the numbers of a Point's position only, not a LineString's.
            let &[lon, lat, ..] = position.as_slice() else {
                let len = position.as_slice().len();
                return Err(RouteError::ShortPosition { index, len });
            };
            let off = |source| RouteError::OffTheMap { index, source };
            Ok(GeoPoint {
                lon: Longitude::try_from(lon).map_err(off)?,
                lat: Latitude::try_from(lat).map_err(off)?,
            })
        });
        match (places.next(), places.next()) {
            (Some(start), Some(second)) => {
                let mut rest = NonEmpty::new(second?);
                for place in places {
                    rest.push(place?);
                }
                Ok(Self {
                    start: start?,
                    rest,
                })
            }
            _ => Err(RouteError::TooFewPositions(count)),
        }
    }

    /// Its places, in order.
    #[cfg(test)]
    pub(crate) fn places(&self) -> impl Iterator<Item = GeoPoint> + '_ {
        std::iter::once(self.start).chain(self.rest.iter().copied())
    }
}

/// A route in the scenario's local frame: two or more points, in order.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RoutePath {
    start: Point,
    rest: NonEmpty<Point>,
}

impl RoutePath {
    /// `line` placed in `frame`.
    #[must_use]
    pub(crate) fn new(line: &GeoLine, frame: &LocalFrame) -> Self {
        Self {
            start: frame.place(line.start),
            rest: line.rest.mapped_ref(|&place| frame.place(place)),
        }
    }

    /// A path through `points` in the local frame, if there are two or more.
    #[cfg(test)]
    pub(super) fn from_points(points: Vec<Point>) -> Option<Self> {
        let mut points = points.into_iter();
        let start = points.next()?;
        let rest = NonEmpty::try_from_vec(points.collect()).ok()?;
        Some(Self { start, rest })
    }

    /// Its first point.
    #[must_use]
    pub(crate) const fn start(&self) -> Point {
        self.start
    }

    /// Its other points, in order: at least one.
    #[must_use]
    pub(crate) fn rest(&self) -> &[Point] {
        &self.rest
    }

    /// Its points, in order.
    pub(crate) fn points(&self) -> impl Iterator<Item = Point> + '_ {
        std::iter::once(self.start).chain(self.rest.iter().copied())
    }

    /// Its length along the ground.
    ///
    /// # Panics
    /// Never: its points come from places on the ellipsoid, so the sum is finite.
    #[must_use]
    pub(crate) fn length(&self) -> Distance {
        let metres = self
            .points()
            .zip(self.rest.iter())
            .map(|(a, b)| ground_distance(a, *b))
            .sum::<f64>();
        #[expect(
            clippy::expect_used,
            reason = "a sum of finite, non-negative distances within the frame: finite and not negative"
        )]
        Distance::try_from(metres).expect("a distance")
    }
}

/// The distance between two points along the ground, metres. √(dx² + dy²) rather than `hypot`,
/// whose last bit differs between libraries: `tools/mobility-reference` must compute the same.
pub(super) fn ground_distance(a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x.get() - a.x.get(), b.y.get() - a.y.get());
    (dx * dx + dy * dy).sqrt()
}
