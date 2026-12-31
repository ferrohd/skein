// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::{Area, Point};

impl Area {
    /// Whether `point` is in it, edges included.
    #[must_use]
    pub(crate) fn contains(&self, point: Point) -> bool {
        (self.min.x.get()..=self.max.x.get()).contains(&point.x.get())
            && (self.min.y.get()..=self.max.y.get()).contains(&point.y.get())
    }
}
