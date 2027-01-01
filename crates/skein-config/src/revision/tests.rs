// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use proptest::prelude::*;
use rstest::rstest;
use skein_common::testing::assert_text_forms;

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
    let revision = Revision::of(bytes);
    assert_eq!(revision.to_string(), text);
    assert_eq!(format!("{revision:?}"), format!("Revision({text})"));
}

/// The revision of the reference `ground` node's `node.toml`.
const GROUND: &str = "15376c483efe41316a493403491f8fa2fd2236d0aafd356642f300b70dc7aa0e";

/// A revision's text is a digest's lowercase hex digits and nothing else, as `Display` writes it.
#[rstest]
#[case::empty("", RevisionError::Length(0))]
#[case::a_short_digest("9f86d081884c7d65", RevisionError::Length(16))]
#[case::one_digit_more(&format!("{GROUND}0"), RevisionError::Length(65))]
#[case::an_odd_count(&GROUND[1..], RevisionError::Length(63))]
#[case::upper_case(&GROUND.to_uppercase(), RevisionError::Character('C'))]
#[case::a_letter_past_f(
    "g5376c483efe41316a493403491f8fa2fd2236d0aafd356642f300b70dc7aa0e",
    RevisionError::Character('g')
)]
#[case::a_double_quote("ab\"c", RevisionError::Character('"'))]
#[case::a_space("ab c", RevisionError::Character(' '))]
#[case::non_ascii("abé", RevisionError::Character('é'))]
fn a_text_other_than_a_digest_in_lowercase_hex_is_no_revision(
    #[case] text: &str,
    #[case] error: RevisionError,
) {
    assert_eq!(text.parse::<Revision>(), Err(error));
}

/// The contract of skein-common's `Kind` (#846, ADR-216), which every kind meets so an error's
/// `HasKind` can name it: checked at compile time until the trait lands.
fn meets_the_kind_contract<K>()
where
    K: Copy
        + Eq
        + std::hash::Hash
        + std::fmt::Debug
        + std::fmt::Display
        + Into<&'static str>
        + std::str::FromStr<Err = skein_common::name::UnknownName>
        + skein_common::name::TextForm
        + strum::VariantArray
        + 'static,
{
}

#[test]
fn the_revision_error_kind_meets_the_kind_contract() {
    meets_the_kind_contract::<RevisionErrorKind>();
}

#[test]
fn every_revision_error_kind_has_its_text_form() {
    assert_text_forms::<RevisionErrorKind>(&["revision-character", "revision-length"]);
}

proptest! {
    #[test]
    fn a_revisions_text_is_64_lowercase_hex_digits(bytes: Vec<u8>) {
        let text = Revision::of(&bytes).to_string();
        prop_assert_eq!(text.len(), 64);
        prop_assert!(text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "{}", text);
    }

    /// A revision's text parses back as the revision.
    #[test]
    fn every_revisions_text_parses_back(bytes: Vec<u8>) {
        let revision = Revision::of(&bytes);
        prop_assert_eq!(revision.to_string().parse::<Revision>(), Ok(revision));
    }
}
