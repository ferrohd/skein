// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use proptest::prelude::*;
use rstest::rstest;

use super::*;

/// FIPS 180-4's examples (NIST's `SHA256.pdf`) and the empty message.
#[rstest]
#[case::no_bytes(
    b"",
    "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
)]
#[case::abc(
    b"abc",
    "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
)]
fn a_revision_is_the_sha_256_of_the_files_bytes(#[case] bytes: &[u8], #[case] text: &str) {
    assert_eq!(Revision::of(bytes).to_string(), text);
}

proptest! {
    #[test]
    fn a_revisions_text_is_64_lowercase_hex_digits(bytes: Vec<u8>) {
        let text = Revision::of(&bytes).to_string();
        prop_assert_eq!(text.len(), 64);
        prop_assert!(text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{}", text);
    }

    #[test]
    fn the_same_bytes_have_the_same_revision_and_one_more_byte_another(bytes: Vec<u8>, extra: u8) {
        prop_assert_eq!(Revision::of(&bytes), Revision::of(&bytes.clone()));
        let longer = [bytes.as_slice(), &[extra]].concat();
        prop_assert_ne!(Revision::of(&bytes), Revision::of(&longer));
    }
}
