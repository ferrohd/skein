// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's mesh passphrase (ADR-091, ADR-098): the testbed makes one per run and gives it to every
//! node. It is never in a scenario, and it is held as a [`Passphrase`], which no log can show.

use skein_passphrase::Passphrase;
use zeroize::Zeroizing;

/// Its characters: letters and digits, which no configuration file or shell needs to quote
/// (ADR-098).
const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
/// Its length: 32 characters, about 190 bits (ADR-098), within the 8–63 a passphrase may have
/// (ADR-076).
const LENGTH: usize = 32;
/// Random bytes from this value up are skipped. Below it the alphabet fits a whole number of times
/// (4 × 62 = 248), so every character is equally likely.
const SKIPPED_FROM: usize = 256 - 256 % ALPHABET.len();

/// A new passphrase from `fill`, which fills a buffer with random bytes: [`getrandom::fill`] in a
/// run. The random bytes and the text made of them are wiped once the passphrase is made, or when
/// `fill` fails (ADR-115).
///
/// # Errors
/// The error of `fill`.
pub(super) fn generate<E>(
    mut fill: impl FnMut(&mut [u8]) -> Result<(), E>,
) -> Result<Passphrase, E> {
    // Never past its capacity, so it never grows, which would leave a copy behind.
    let mut text = Zeroizing::new(Vec::with_capacity(LENGTH));
    let mut random = Zeroizing::new([0_u8; LENGTH]);
    while text.len() < LENGTH {
        fill(random.as_mut_slice())?;
        let missing = LENGTH.saturating_sub(text.len());
        text.extend(random.iter().filter_map(|&b| character(b)).take(missing));
    }
    #[expect(
        clippy::expect_used,
        reason = "LENGTH characters of ALPHABET are 8–63 printable ASCII characters"
    )]
    let passphrase = Passphrase::from_file_content(&text).expect("a valid passphrase");
    Ok(passphrase)
}

/// The character a random byte stands for, if it is below [`SKIPPED_FROM`].
fn character(byte: u8) -> Option<u8> {
    let index = usize::from(byte);
    if index >= SKIPPED_FROM {
        return None;
    }
    ALPHABET.get(index.checked_rem(ALPHABET.len())?).copied()
}

#[cfg(test)]
mod tests;
