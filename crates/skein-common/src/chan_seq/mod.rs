// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The order in which a mesh uses its allowed `mesh5` pairs (05 §3.4, ADR-060, ADR-078).
//!
//! Every node of a mesh derives the same [`PairSequence`] from the mesh ID: the first pair is the
//! operating pair, the others are the radar move targets in order. Different meshes start on each
//! allowed pair with equal probability (A-REG-2). The algorithm is frozen; a new one gets a new
//! [`ChanSeqAlgorithm`] variant, announced in gossip (ADR-060).

use std::fmt;
use std::num::NonZeroUsize;
use std::str::FromStr;

use crate::config::MeshId;
use crate::name::{UnknownName, parse_name};
use crate::non_empty::NonEmpty;
use crate::regulatory::{AllowedPairs, Pair40};

mod v1;

/// A pair-sequence algorithm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChanSeqAlgorithm {
    /// `chan-seq-v1` (ADR-060, ADR-078).
    V1,
}

impl ChanSeqAlgorithm {
    /// Every algorithm; with [`Self::as_str`] the only list of names (parsing and printing).
    pub const ALL: [Self; 1] = [Self::V1];

    /// The algorithm ID, as announced in gossip.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::V1 => "chan-seq-v1",
        }
    }
}

impl fmt::Display for ChanSeqAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ChanSeqAlgorithm {
    type Err = UnknownName;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_name("pair-sequence algorithm", &Self::ALL, Self::as_str, s)
    }
}

/// The allowed pairs of a mesh in the order the mesh uses them: a reordering of the
/// [`AllowedPairs`] it was derived from, so it is never empty and has no duplicates.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PairSequence {
    algorithm: ChanSeqAlgorithm,
    pairs: NonEmpty<Pair40>,
}

impl PairSequence {
    /// The algorithm that produced the sequence.
    #[must_use]
    pub const fn algorithm(&self) -> ChanSeqAlgorithm {
        self.algorithm
    }

    /// The operating pair: where the mesh starts and returns to (05 §3.4).
    #[must_use]
    pub const fn operating(&self) -> Pair40 {
        *self.pairs.first()
    }

    /// The radar move targets after the operating pair, in order.
    #[must_use]
    pub fn moves(&self) -> &[Pair40] {
        self.pairs.rest()
    }

    /// The number of pairs.
    #[must_use]
    pub const fn count(&self) -> NonZeroUsize {
        self.pairs.count()
    }

    /// All pairs in order, the operating pair first.
    pub fn iter(&self) -> impl Iterator<Item = Pair40> + '_ {
        self.pairs.iter().copied()
    }
}

/// The pair sequence of the mesh `mesh_id` over `pairs` with `algorithm`.
#[must_use]
pub fn pair_sequence(
    algorithm: ChanSeqAlgorithm,
    mesh_id: &MeshId,
    pairs: &AllowedPairs,
) -> PairSequence {
    let ordered = match algorithm {
        ChanSeqAlgorithm::V1 => v1::order(mesh_id, pairs),
    };
    PairSequence {
        algorithm,
        pairs: ordered,
    }
}

#[cfg(test)]
mod tests;
