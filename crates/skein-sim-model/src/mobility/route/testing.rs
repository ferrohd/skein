// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use skein_common::non_empty::NonEmpty;

use crate::geo::{GeoPoint, Point};

use super::{GeoLine, RouteError, RoutePath};

impl RouteError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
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

impl GeoLine {
    /// Its places, in order.
    pub(crate) fn places(&self) -> impl Iterator<Item = GeoPoint> + '_ {
        std::iter::once(self.start).chain(self.rest.iter().copied())
    }
}

impl RoutePath {
    /// A path through `points` in the local frame, if there are two or more.
    pub(in crate::mobility) fn from_points(points: Vec<Point>) -> Option<Self> {
        let mut points = points.into_iter();
        let start = points.next()?;
        let rest = NonEmpty::try_from_vec(points.collect()).ok()?;
        Some(Self { start, rest })
    }
}
