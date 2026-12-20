// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The simulator's seeded random numbers, `sim-rng-v1` (ADR-101): the same draws for the same run
//! seed in every release, so a scenario repeats exactly. Each draw has its own stream, keyed by
//! what it is for and what it concerns, so a link's draw depends only on its two nodes, not on how
//! many other nodes the run has or the order it draws in.
//!
//! ```text
//! key     = SHA-256(b"skein-sim-rng-v1" ‖ 0x00 ‖ purpose ‖ 0x00 ‖ run seed, u64 LE ‖ parts)
//! words   = ChaCha20 keystream (RFC 8439; key, nonce = 12 zero bytes, counter from 0), LE u32
//! uniform = ((word₁ >> 11) · 2^32 + word₂) · 2^−53, in [0, 1)
//! normal  = √(−2 ln(1 − u₁)) · cos(2π u₂), from two uniforms (Box–Muller, first value)
//! ```
//!
//! `tools/link-budget-reference` implements it independently; its vectors are the golden ones.

use std::f64::consts::TAU;

use chacha20::ChaCha20;
use chacha20::cipher::{KeyIvInit as _, StreamCipher as _};
use sha2::{Digest as _, Sha256};

use crate::scenario::Seed;

/// Domain separation of the key hash, and the version of the algorithm.
const DOMAIN: &[u8] = b"skein-sim-rng-v1";
/// Ends the domain and the purpose in the key hash, which neither contains.
const SEPARATOR: &[u8] = &[0];
/// The ChaCha20 nonce: 12 zero bytes.
const NONCE: [u8; 12] = [0; 12];
/// Words in one 64-byte ChaCha20 block.
const WORDS_PER_BLOCK: usize = 16;
/// The bits of the first word a uniform keeps: 53 bits in all, an `f64`'s precision.
const HIGH_BITS_SHIFT: u32 = 11;
/// 2^32, the weight of the first word's bits.
const WORD_SPAN: f64 = 4_294_967_296.0;
/// 2^−53, the step between uniforms.
const UNIFORM_STEP: f64 = 1.0 / 9_007_199_254_740_992.0;

/// What a stream is for: each purpose has its own streams, so adding one never shifts another's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// A link's shadowing draw (ADR-101).
    Shadowing,
}

impl Purpose {
    /// The purpose's bytes in the key hash.
    const fn tag(self) -> &'static [u8] {
        match self {
            Self::Shadowing => b"shadowing",
        }
    }
}

/// The random numbers of one purpose and one thing it concerns.
pub struct Stream {
    cipher: ChaCha20,
    words: [u32; WORDS_PER_BLOCK],
    next: usize,
}

impl std::fmt::Debug for Stream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stream").finish_non_exhaustive()
    }
}

impl Stream {
    /// The stream of `purpose` for `parts` (e.g. a link's two node IDs) in the run of `seed`.
    #[must_use]
    pub fn new(seed: Seed, purpose: Purpose, parts: &[u8]) -> Self {
        let key: [u8; 32] = Sha256::new()
            .chain_update(DOMAIN)
            .chain_update(SEPARATOR)
            .chain_update(purpose.tag())
            .chain_update(SEPARATOR)
            .chain_update(seed.get().to_le_bytes())
            .chain_update(parts)
            .finalize()
            .into();
        Self {
            cipher: ChaCha20::new(&key.into(), &NONCE.into()),
            words: [0; WORDS_PER_BLOCK],
            next: WORDS_PER_BLOCK,
        }
    }

    /// The next keystream word.
    pub fn next_word(&mut self) -> u32 {
        if self.next == WORDS_PER_BLOCK {
            // The 32-bit block counter would only wrap after 256 GiB of keystream.
            let mut block = [0_u8; 4 * WORDS_PER_BLOCK];
            self.cipher.apply_keystream(&mut block);
            for (word, bytes) in self.words.iter_mut().zip(block.as_chunks::<4>().0) {
                *word = u32::from_le_bytes(*bytes);
            }
            self.next = 0;
        }
        let word = self.words[self.next];
        // At most WORDS_PER_BLOCK: refilled above when it gets there.
        self.next = self.next.saturating_add(1);
        word
    }

    /// A uniform number in [0, 1), a multiple of 2^−53: exact in any `f64` arithmetic.
    pub fn uniform(&mut self) -> f64 {
        let high = f64::from(self.next_word() >> HIGH_BITS_SHIFT);
        let low = f64::from(self.next_word());
        (high * WORD_SPAN + low) * UNIFORM_STEP
    }

    /// A standard normal number (mean 0, standard deviation 1).
    pub fn standard_normal(&mut self) -> f64 {
        // 1 − u₁ is in (0, 1], so the logarithm is finite.
        let radius = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
        radius * (TAU * self.uniform()).cos()
    }
}

#[cfg(test)]
mod tests;
