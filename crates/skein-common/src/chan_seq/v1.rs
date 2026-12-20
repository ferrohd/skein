// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `chan-seq-v1`, exactly as specified in ADR-078 (frozen, ADR-060):
//!
//! ```text
//! seed  = SHA-256(b"skein-chan-v1" ‖ UTF-8 mesh ID)
//! words = ChaCha20 keystream (RFC 8439; key = seed, nonce = 12 zero bytes, counter from 0),
//!         read as consecutive little-endian u32
//! pairs = allowed pairs, ascending primary channel
//! for i = n−1 down to 1: j = uniform_below(i + 1); swap(pairs[i], pairs[j])
//! uniform_below(b): draw words until x < 2^32 − (2^32 mod b); return x mod b
//! ```

use std::num::{NonZeroU32, NonZeroU64};

use chacha20::ChaCha20;
use chacha20::cipher::{KeyIvInit, StreamCipher};
use sha2::{Digest, Sha256};

use crate::config::MeshId;
use crate::non_empty::NonEmpty;
use crate::regulatory::{AllowedPairs, Pair40};

/// Domain separation of the seed hash (ADR-060).
const DOMAIN: &[u8] = b"skein-chan-v1";
/// The ChaCha20 nonce: 12 zero bytes (ADR-078).
const NONCE: [u8; 12] = [0; 12];
/// Size of the space a keystream word covers: 2^32.
const WORD_SPAN: u64 = 1 << 32;
/// Words in one 64-byte ChaCha20 block.
const WORDS_PER_BLOCK: usize = 16;

/// The 32-byte seed of a mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Seed([u8; 32]);

impl Seed {
    /// SHA-256 of the domain tag followed by the mesh ID bytes.
    pub(super) fn derive(mesh_id: &MeshId) -> Self {
        Self(
            Sha256::new()
                .chain_update(DOMAIN)
                .chain_update(mesh_id.as_bytes())
                .finalize()
                .into(),
        )
    }

    #[cfg(test)]
    pub(super) const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    #[cfg(test)]
    pub(super) const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// An endless source of 32-bit words. Endless by type: the sampler never has to handle running
/// out.
pub(super) trait WordSource {
    /// The next word.
    fn next_word(&mut self) -> u32;
}

/// The ChaCha20 keystream of a seed, as little-endian words.
pub(super) struct Keystream {
    cipher: ChaCha20,
    words: [u32; WORDS_PER_BLOCK],
    next: usize,
}

impl Keystream {
    pub(super) fn new(seed: &Seed) -> Self {
        Self {
            cipher: ChaCha20::new(&seed.0.into(), &NONCE.into()),
            words: [0; WORDS_PER_BLOCK],
            next: WORDS_PER_BLOCK,
        }
    }

    /// Fetches the next 64-byte block. The 32-bit block counter would only overflow after 256 GiB
    /// of keystream; a sequence needs a few words.
    fn refill(&mut self) {
        let mut block = [0u8; 4 * WORDS_PER_BLOCK];
        self.cipher.apply_keystream(&mut block);
        for (word, bytes) in self.words.iter_mut().zip(block.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*bytes);
        }
        self.next = 0;
    }
}

impl WordSource for Keystream {
    fn next_word(&mut self) -> u32 {
        if self.next == WORDS_PER_BLOCK {
            self.refill();
        }
        let word = self.words[self.next];
        // At most WORDS_PER_BLOCK: refilled above when it gets there.
        self.next = self.next.saturating_add(1);
        word
    }
}

/// A uniformly distributed integer below `bound`: words at or above the largest multiple of
/// `bound` that fits in 2^32 are rejected, so every result is exactly equally likely.
pub(super) fn uniform_below(bound: NonZeroU32, source: &mut impl WordSource) -> u32 {
    // The remainder is below `bound` ≤ 2^32 = WORD_SPAN, so the subtraction never saturates.
    let limit = WORD_SPAN.saturating_sub(WORD_SPAN % NonZeroU64::from(bound));
    loop {
        let word = source.next_word();
        if u64::from(word) < limit {
            return word % bound;
        }
    }
}

/// Durstenfeld's Fisher–Yates shuffle from the last position down.
pub(super) fn shuffle<T>(items: &mut NonEmpty<T>, source: &mut impl WordSource) {
    #[expect(
        clippy::expect_used,
        reason = "an invariant: at most 18 distinct 40 MHz pairs exist"
    )]
    let count = u32::try_from(items.count().get()).expect(
        "chan-seq-v1 draws positions from 32-bit words; at most 18 distinct 40 MHz pairs exist",
    );
    for i in (1..count).rev() {
        let j = uniform_below(NonZeroU32::MIN.saturating_add(i), source);
        items.swap(position(i), position(j));
    }
}

/// A drawn position as a list index.
#[expect(
    clippy::as_conversions,
    reason = "u32 to usize widens (asserted below); std has no From for it"
)]
const fn position(n: u32) -> usize {
    const { assert!(usize::BITS >= u32::BITS) };
    n as usize
}

/// The `chan-seq-v1` order of `pairs` for `mesh_id`.
pub(super) fn order(mesh_id: &MeshId, pairs: &AllowedPairs) -> NonEmpty<Pair40> {
    let mut ordered = pairs.to_non_empty();
    shuffle(&mut ordered, &mut Keystream::new(&Seed::derive(mesh_id)));
    ordered
}
