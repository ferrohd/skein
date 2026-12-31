// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The simulator's seeded random numbers, `sim-rng-v1` (ADR-101): the same draws for the same run
//! seed in every release, so a scenario repeats. Words and uniforms are exact; a normal draw uses
//! the platform's `ln` and `cos`, so it is the same to 1e-12 (the golden vectors' tolerance), not
//! to the bit. Each draw has its own stream, keyed by what it is for and what it concerns, so a
//! link's draw depends only on its two nodes, not on how many other nodes the run has or the
//! order it draws in.
//!
//! ```text
//! key     = SHA-256(b"skein-sim-rng-v1" ‖ 0x00 ‖ purpose ‖ 0x00 ‖ run seed, u64 LE ‖ parts)
//! words   = ChaCha20 keystream (RFC 8439; key, nonce = 12 zero bytes, counter from 0), LE u32
//! uniform = ((word₁ >> 11) · 2^32 + word₂) · 2^−53, in [0, 1)
//! normal  = √(−2 ln(1 − u₁)) · cos(2π u₂), from two uniforms (Box–Muller, first value)
//! score   = word₁ · 2^32 + word₂, a u64 (a node's rank in its group's draws, ADR-195)
//! ```
//!
//! `tools/link-budget-reference` implements it independently; its vectors are the golden ones.

use std::f64::consts::TAU;

use sha2::{Digest as _, Sha256};
use skein_common::identity::NodeId;
use skein_common::keystream::Keystream;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};

use crate::ids::{FlowIndex, Link, Seed};

/// Domain separation of the key hash, and the version of the algorithm.
const DOMAIN: &[u8] = b"skein-sim-rng-v1";
/// Ends the domain and the purpose in the key hash, which neither contains.
const SEPARATOR: &[u8] = &[0];
/// The bits of the first word a uniform keeps: 53 bits in all, an `f64`'s precision.
const HIGH_BITS_SHIFT: u32 = 11;
/// 2^32, the weight of the first word's bits.
const WORD_SPAN: f64 = 4_294_967_296.0;
/// 2^−53, the step between uniforms.
const UNIFORM_STEP: f64 = 1.0 / 9_007_199_254_740_992.0;

/// What a stream is for, with what it concerns: each purpose has its own streams, keyed by parts of
/// its own type, so adding one never shifts another's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EnumDiscriminants)]
#[strum_discriminants(
    name(PurposeKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "A purpose without what it concerns. The text form is its tag in the key hash."
)]
pub(crate) enum Purpose {
    /// A link's shadowing draw (ADR-101).
    #[strum_discriminants(strum(to_string = "shadowing"))]
    Shadowing(
        /// The link: its two nodes, lower ID first (ADR-101 item 5).
        Link,
    ),
    /// A node's random place in its group's area (ADR-104 item 3).
    #[strum_discriminants(strum(to_string = "placement"))]
    Placement(
        /// The node, by its ID.
        NodeId,
    ),
    /// A node's random-waypoint trips (ADR-104 item 3).
    #[strum_discriminants(strum(to_string = "mobility"))]
    Mobility(
        /// The node, by its ID.
        NodeId,
    ),
    /// What a node of a flow draws (ADR-121).
    #[strum_discriminants(strum(to_string = "traffic"))]
    Traffic {
        /// The flow's index in the scenario's `[[traffic]]` tables, from 0.
        flow: FlowIndex,
        /// The node, by its ID.
        node: NodeId,
    },
    /// A node's score in its group's draws (ADR-195).
    #[strum_discriminants(strum(to_string = "draw"))]
    Draw(
        /// The node, by its ID.
        NodeId,
    ),
}

impl TextForm for PurposeKind {
    const WHAT: &'static str = "random stream purpose";
}

impl Purpose {
    /// Which purpose it is.
    #[must_use]
    pub(crate) fn kind(self) -> PurposeKind {
        self.into()
    }

    /// What it concerns, as the last bytes of the key hash.
    fn parts(self) -> KeyParts {
        match self {
            Self::Shadowing(link) => KeyParts::Link(link.nodes().map(NodeId::get)),
            Self::Placement(node) | Self::Mobility(node) | Self::Draw(node) => {
                KeyParts::Node([node.get()])
            }
            Self::Traffic { flow, node } => {
                let [a, b, c, d] = flow.get().to_le_bytes();
                KeyParts::FlowNode([a, b, c, d, node.get()])
            }
        }
    }
}

/// The bytes a purpose adds to the key hash: one node ID, a link's two, or a flow's index (u32 LE)
/// and a node ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyParts {
    /// A node's ID.
    Node([u8; 1]),
    /// A link's two IDs, lower first.
    Link([u8; 2]),
    /// A flow's index and a node's ID.
    FlowNode([u8; 5]),
}

impl AsRef<[u8]> for KeyParts {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Node(id) => id,
            Self::Link(ids) => ids,
            Self::FlowNode(parts) => parts,
        }
    }
}

/// The random numbers of one purpose and one thing it concerns.
#[derive(Debug)]
pub(crate) struct Stream(Keystream);

impl Stream {
    /// The stream of `purpose` in the run of `seed`.
    #[must_use]
    pub(crate) fn new(seed: Seed, purpose: Purpose) -> Self {
        let tag: &'static str = purpose.kind().into();
        let key: [u8; 32] = Sha256::new()
            .chain_update(DOMAIN)
            .chain_update(SEPARATOR)
            .chain_update(tag.as_bytes())
            .chain_update(SEPARATOR)
            .chain_update(seed.get().to_le_bytes())
            .chain_update(purpose.parts())
            .finalize()
            .into();
        Self(Keystream::new(&key))
    }

    /// The next keystream word.
    pub(crate) fn next_word(&mut self) -> u32 {
        self.0.next_word()
    }

    /// A uniform number in [0, 1), a multiple of 2^−53: exact in any `f64` arithmetic.
    pub(crate) fn uniform(&mut self) -> f64 {
        let high = f64::from(self.next_word() >> HIGH_BITS_SHIFT);
        let low = f64::from(self.next_word());
        (high * WORD_SPAN + low) * UNIFORM_STEP
    }

    /// The next two words as one number, the first the high half: a score whose order is the
    /// words' (ADR-195).
    pub(crate) fn score(&mut self) -> u64 {
        let high = u64::from(self.next_word());
        let low = u64::from(self.next_word());
        high << 32 | low
    }

    /// A standard normal number (mean 0, standard deviation 1).
    pub(crate) fn standard_normal(&mut self) -> f64 {
        // 1 − u₁ is in (0, 1], so the logarithm is finite.
        let radius = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
        radius * (TAU * self.uniform()).cos()
    }
}

#[cfg(test)]
mod tests;
