// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A link's shadowing draw (ADR-101): one standard normal z per pair of nodes and run, from the
//! run's seed. It is the same in both directions, as the obstruction between two antennas is, and
//! the same on both bands, each scaling it by its own σ. It does not change while the nodes move:
//! spatially correlated shadowing waits for a calibrated decorrelation distance (HW-M2).

use crate::ids::{Link, Seed};
use crate::random::{Purpose, Stream};

/// A draw from the standard normal distribution (mean 0, standard deviation 1).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub(crate) struct StandardNormal(f64);

impl StandardNormal {
    /// No shadowing.
    #[cfg(test)]
    pub(crate) const ZERO: Self = Self(0.0);

    skein_common::getters! {
        /// The draw.
        pub(crate) const fn get(self) -> f64 = self.0;
    }

    /// A given draw, for tests.
    #[cfg(test)]
    pub(super) const fn new(value: f64) -> Self {
        Self(value)
    }
}

/// The shadowing draw of `link` in the run of `seed`: a link is the same from either end.
#[must_use]
pub(crate) fn link_draw(seed: Seed, link: Link) -> StandardNormal {
    StandardNormal(Stream::new(seed, Purpose::Shadowing(link)).standard_normal())
}
