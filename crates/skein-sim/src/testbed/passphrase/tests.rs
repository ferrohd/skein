// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the run's mesh passphrase.

use std::convert::Infallible;

use super::*;

#[test]
fn a_passphrase_is_32_letters_and_digits_and_new_each_time() {
    let first = generate(getrandom::fill).expect("random bytes");
    let second = generate(getrandom::fill).expect("random bytes");
    for passphrase in [&first, &second] {
        let text = passphrase.expose_secret();
        assert_eq!(text.len(), 32);
        assert!(text.bytes().all(|b| b.is_ascii_alphanumeric()));
    }
    assert_ne!(first.expose_secret(), second.expose_secret());
}

#[test]
fn bytes_that_would_favour_some_characters_are_skipped() {
    // 248 and 255 are skipped; 0 and 62 are `A`, 61 and 247 are `9`. Two thirds are kept, so
    // a second buffer is needed.
    let mut source = [248_u8, 0, 255, 61, 62, 247].into_iter().cycle();
    let mut fills = 0_u32;
    let passphrase = generate(|buffer: &mut [u8]| {
        fills = fills.saturating_add(1);
        buffer.fill_with(|| source.next().unwrap_or_default());
        Ok::<(), Infallible>(())
    })
    .expect("infallible");
    assert_eq!(passphrase.expose_secret(), "A9".repeat(16));
    assert_eq!(fills, 2);
}

#[test]
fn a_source_that_fails_makes_no_passphrase() {
    let failed = generate(|_: &mut [u8]| Err("no entropy"));
    assert!(matches!(failed, Err("no entropy")));
}

#[test]
fn every_byte_below_the_skipped_ones_maps_onto_the_alphabet_evenly() {
    let mut counts = [0_u32; ALPHABET.len()];
    for byte in 0..=u8::MAX {
        if let Some(c) = character(byte) {
            let index = ALPHABET
                .iter()
                .position(|&a| a == c)
                .expect("in the alphabet");
            counts[index] = counts[index].saturating_add(1);
        }
    }
    assert_eq!(counts, [4; ALPHABET.len()]);
}
