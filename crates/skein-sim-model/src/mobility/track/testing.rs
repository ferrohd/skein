// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::{Track, Waypoint};

impl Track {
    /// Its waypoints, in time order.
    #[must_use]
    pub(crate) fn waypoints(&self) -> &[Waypoint] {
        &self.waypoints
    }
}
