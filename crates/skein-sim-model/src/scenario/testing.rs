// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use std::time::Duration;

use crate::ids::Seed;
use crate::propagation::Bands;

use super::{Flow, Problem, ProblemKind, Scenario, Timeline};

impl Problem {
    /// What it is, which the tests compare.
    #[must_use]
    pub(crate) const fn kind(&self) -> &ProblemKind {
        &self.kind
    }
}

impl ProblemKind {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NoNodes => "no-nodes",
            Self::DuplicateNodeId(_) => "duplicate-node-id",
            Self::DuplicateGroupName(_) => "duplicate-group-name",
            Self::NodeCountWithoutGroups => "node-count-without-groups",
            Self::GroupsWithoutNodeCount => "groups-without-node-count",
            Self::NodeCountDoesNotFit(_) => "node-count-does-not-fit",
            Self::Target(problem) => problem.kind(),
            Self::Event(problem) => problem.kind(),
            Self::Traffic(problem) => problem.kind(),
            Self::Assert(problem) => problem.kind(),
            Self::RouteFile { source, .. } => source.kind(),
            Self::RouteWithoutGeoOrigin => "route-without-geo-origin",
            Self::Settings(error) => error.kind(),
            Self::PlacementOutOfFrame => "placement-out-of-frame",
            Self::TooManyTrips { .. } => "too-many-trips",
        }
    }
}

impl Scenario {
    /// How long a run lasts.
    #[must_use]
    pub(crate) const fn duration(&self) -> Duration {
        self.spec.duration
    }

    /// The seed of every random choice of a run.
    #[must_use]
    pub(crate) const fn seed(&self) -> Seed {
        self.spec.seed
    }

    /// Each band's propagation.
    #[must_use]
    pub(crate) const fn bands(&self) -> &Bands {
        &self.spec.bands
    }

    /// The default run's events, in time order (file order within a time).
    #[must_use]
    pub(crate) const fn events(&self) -> &Timeline {
        self.default.events()
    }

    /// The default run's flows, in file order.
    #[must_use]
    pub(crate) fn traffic(&self) -> &[Flow] {
        self.default.traffic()
    }
}
