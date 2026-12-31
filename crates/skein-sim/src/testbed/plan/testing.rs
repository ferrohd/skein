// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Plans no run makes, for the testbed's tests.

use skein_common::identity::NodeId;
use skein_sim_model::scenario::Timeline;

use super::Plan;

impl Plan {
    /// The same plan without `node`, whose radios stay in the link plan: a plan [`Plan::of`] never
    /// makes, in which no radio of `node` exists to read the `card_max` of.
    pub(in crate::testbed) fn without_node(mut self, node: NodeId) -> Self {
        self.nodes.retain(|bed| bed.id != node);
        self
    }

    /// The same plan with `events`, which may name nodes it lacks: a plan [`Plan::of`] never
    /// makes, whose events the setup cannot place.
    pub(in crate::testbed) fn with_events(self, events: Timeline) -> Self {
        Self { events, ..self }
    }
}
