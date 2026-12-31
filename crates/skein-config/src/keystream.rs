// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A ChaCha20 keystream read as little-endian 32-bit words (RFC 8439; nonce of 12 zero bytes,
//! block counter from 0): the random words of `chan-seq-v1` (ADR-078) and of the simulator's
//! `sim-rng-v1` (ADR-101). Both algorithms are frozen, and their golden vectors pin this reading.

use std::fmt;

use chacha20::ChaCha20;
use chacha20::cipher::{KeyIvInit as _, StreamCipher as _};

/// The ChaCha20 nonce of both algorithms: 12 zero bytes (ADR-078, ADR-101).
const NONCE: [u8; 12] = [0; 12];
/// Words in one 64-byte ChaCha20 block.
const WORDS_PER_BLOCK: usize = 16;

/// The keystream of a 32-byte key, one word after the other. Endless: the 32-bit block counter
/// would only wrap after 256 GiB, and a user draws a few words.
pub struct Keystream {
    cipher: ChaCha20,
    words: [u32; WORDS_PER_BLOCK],
    next: usize,
}

impl Keystream {
    /// The keystream of `key`, from its first word.
    #[must_use]
    pub fn new(key: &[u8; 32]) -> Self {
        Self {
            cipher: ChaCha20::new(key.into(), &NONCE.into()),
            words: [0; WORDS_PER_BLOCK],
            next: WORDS_PER_BLOCK,
        }
    }

    /// The next word.
    pub fn next_word(&mut self) -> u32 {
        if self.next == WORDS_PER_BLOCK {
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
}

/// The cipher's state stays out of the output.
impl fmt::Debug for Keystream {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Keystream").finish_non_exhaustive()
    }
}
