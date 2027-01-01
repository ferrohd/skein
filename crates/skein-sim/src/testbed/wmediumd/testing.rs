// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::StationIndex;

impl StationIndex {
    /// The index, as wmediumd counts: the station's place in the file's `ids`.
    #[must_use]
    pub(crate) const fn get(self) -> usize {
        self.0
    }
}
