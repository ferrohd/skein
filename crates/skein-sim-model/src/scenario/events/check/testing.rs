// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use crate::scenario::events::Event;

use super::{EventProblem, Sorted, Timeline};

impl EventProblem {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::AfterTheEnd { .. } => "event-after-the-end",
            Self::NotANode(_) => "not-a-node",
            Self::LinkToItself(_) => "link-to-itself",
            Self::Power { .. } => "power-state",
            Self::NoMesh5 { .. } => "no-mesh5",
            Self::NotAGateway { .. } => "not-a-gateway",
            Self::Uplink { .. } => "uplink-state",
            Self::NoEud { .. } => "no-eud",
            Self::Eud { .. } => "eud-state",
            Self::Link { .. } => "link-state",
            Self::JamOverlap { .. } => "jam-overlap",
        }
    }
}

impl Timeline {
    /// `events` in time order and their order within a time, unchecked: for tests.
    pub(crate) fn unchecked(events: impl IntoIterator<Item = Event>) -> Self {
        let Sorted(events) = Sorted::new(events.into_iter().map(|event| ((), event)).collect());
        Self(events.into_iter().map(|((), event)| event).collect())
    }
}
