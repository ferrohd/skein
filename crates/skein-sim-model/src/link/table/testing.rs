// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only tests use of this module's types, this crate's and other crates' (feature
//! `test-util`): no binary compiles it.

use skein_common::radio::Band;

use crate::ids::Seed;
use crate::propagation::Bands;
use crate::scenario::Timeline;

use super::LinkPlan;

impl LinkPlan {
    /// No radios: the plan of the testbed's tests that need no links (feature `test-util`).
    pub fn none() -> Self {
        Self {
            radios: Vec::new(),
            unreadable: Vec::new(),
            bands: Bands::new(
                crate::propagation::Propagation::placeholder(Band::Mesh24),
                crate::propagation::Propagation::placeholder(Band::Mesh5),
            ),
            seed: Seed::from(0),
            events: Timeline::default(),
        }
    }
}
