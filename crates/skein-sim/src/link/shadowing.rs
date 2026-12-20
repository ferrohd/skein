// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A link's shadowing draw (ADR-101): one standard normal z per pair of nodes and run, from the
//! run's seed. It is the same in both directions, as the obstruction between two antennas is, and
//! the same on both bands, each scaling it by its own σ. It does not change while the nodes move:
//! spatially correlated shadowing waits for a calibrated decorrelation distance (HW-M2).

use skein_common::config::NodeId;

use crate::random::{Purpose, Stream};
use crate::scenario::Seed;

/// A draw from the standard normal distribution (mean 0, standard deviation 1).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct StandardNormal(f64);

impl StandardNormal {
    /// No shadowing.
    pub const ZERO: Self = Self(0.0);

    /// The draw.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }

    /// A given draw, for tests.
    #[cfg(test)]
    pub(super) const fn new(value: f64) -> Self {
        Self(value)
    }
}

/// The shadowing draw of the link between `a` and `b` in the run of `seed`: the same whichever
/// end comes first.
#[must_use]
pub fn link_draw(seed: Seed, a: NodeId, b: NodeId) -> StandardNormal {
    let (low, high) = if a <= b { (a, b) } else { (b, a) };
    StandardNormal(
        Stream::new(seed, Purpose::Shadowing, &[low.get(), high.get()]).standard_normal(),
    )
}
