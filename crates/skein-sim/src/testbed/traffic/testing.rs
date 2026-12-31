// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::Setting;

impl Setting {
    /// The setting of `run`, for tests.
    #[must_use]
    pub(crate) fn of(run: &skein_sim_model::scenario::Run) -> Self {
        Self::new(
            run.duration(),
            run.seed(),
            run.nodes()
                .iter()
                .map(|(&id, node)| (id, node.eud().map(|eud| eud.igmp))),
        )
    }
}
