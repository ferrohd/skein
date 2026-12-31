// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The order in which a mesh uses its allowed `mesh5` pairs (05 §3.4, ADR-060, ADR-078).
//!
//! Every node of a mesh derives the same [`PairSequence`] from the mesh ID: the first pair is the
//! operating pair, the others are the radar move targets in order. Different meshes start on each
//! allowed pair with equal probability (A-REG-2). The algorithm is frozen; a new one gets a new
//! [`ChanSeqAlgorithm`] variant, announced in gossip (ADR-060).

use std::num::NonZeroUsize;

use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use skein_common::identity::MeshId;
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use skein_common::radio::Pair40;
use skein_profiles::{AllowedPairs, ChannelSelection};

mod v1;

/// A pair-sequence algorithm. The text form is the algorithm ID, as announced in gossip.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChanSeqAlgorithm {
    /// `chan-seq-v1` (ADR-060, ADR-078).
    #[strum(to_string = "chan-seq-v1")]
    V1,
}

impl TextForm for ChanSeqAlgorithm {
    const WHAT: &'static str = "pair-sequence algorithm";
}

impl ChanSeqAlgorithm {
    /// The algorithm that orders the pairs as a profile's `channelSelection` says (05 §3.4):
    /// `hash(meshId)` is `chan-seq-v1` (ADR-060, ADR-078).
    #[must_use]
    pub(crate) const fn of(selection: ChannelSelection) -> Self {
        match selection {
            ChannelSelection::MeshIdHash => Self::V1,
        }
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
    pub fn operating(&self) -> Pair40 {
        *self.pairs.first()
    }

    /// The radar move targets after the operating pair, in order.
    #[must_use]
    pub fn moves(&self) -> &[Pair40] {
        // Never out of range: a sequence has at least one pair.
        &self.pairs[1..]
    }

    /// The number of pairs.
    #[must_use]
    pub fn count(&self) -> NonZeroUsize {
        self.pairs.len_nonzero()
    }

    /// All pairs in order, the operating pair first.
    pub fn iter(&self) -> impl Iterator<Item = Pair40> + '_ {
        self.pairs.iter().copied()
    }
}

/// The pair sequence of the mesh `mesh_id` over `pairs` with `algorithm`.
#[must_use]
pub(crate) fn pair_sequence(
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
