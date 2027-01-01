// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use proptest::prelude::*;
use rstest::rstest;
use skein_common::testing::assert_text_forms;

use super::*;
use crate::testing::{request, tag};

/// Any opaque-tag this crate takes: `%x21 / %x23-7E`, up to 64 characters.
fn opaque() -> impl Strategy<Value = String> {
    "[!#-~]{0,64}"
}

/// A byte a field value may hold, as `HeaderValue` takes it: HTAB, SP to `~`, and obs-text
/// (`0x80`–`0xFF`), the bytes of an entity tag's grammar most often.
fn field_byte() -> impl Strategy<Value = u8> {
    prop_oneof![
        4 => proptest::sample::select(b"\"\t ,*W/abc!#~".to_vec()),
        1 => 0x20_u8..=0x7e,
        1 => 0x80_u8..=0xff,
    ]
}

/// Whether `bytes` are one strong tag in its field form, empty list elements and optional
/// whitespace around it aside: the grammar, written apart from the code that parses it.
fn is_one_strong_tag(bytes: &[u8]) -> bool {
    let is_separator = |byte: &u8| matches!(byte, b' ' | b'\t' | b',');
    let Some(start) = bytes.iter().position(|byte| !is_separator(byte)) else {
        return false;
    };
    let end = bytes
        .iter()
        .rposition(|byte| !is_separator(byte))
        .map_or(start, |end| end.saturating_add(1));
    let tag = &bytes[start..end];
    tag.len() >= 2
        && tag.first() == Some(&b'"')
        && tag.last() == Some(&b'"')
        && tag[1..tag.len().saturating_sub(1)]
            .iter()
            .all(|&byte| byte == 0x21 || (0x23..=0x7e).contains(&byte))
}

proptest! {
    /// Every tag goes into a request as a client writes it and comes out as a server reads it,
    /// and so does no tag, as `If-None-Match: *`.
    #[test]
    fn every_precondition_round_trips_through_a_header_map(opaque in proptest::option::of(opaque())) {
        let precondition = Precondition::of(opaque.map(|opaque| tag(&opaque)));
        let mut headers = HeaderMap::new();
        precondition.insert_into(&mut headers);
        prop_assert_eq!(Precondition::try_from(&headers), Ok(precondition));
    }

    /// A precondition passes for its own file and for no other: an `If-Match` for its tag alone,
    /// `If-None-Match: *` for no file alone, a file without a tag included (RFC 9110 §13.1.2).
    #[test]
    fn a_precondition_passes_for_its_file_alone(mine in opaque(), other in opaque()) {
        prop_assume!(mine != other);
        let (mine, other) = (tag(&mine), tag(&other));
        let revised = Precondition::of(Some(mine.clone()));
        prop_assert!(revised.passes(Current::Tagged(&mine)));
        prop_assert!(!revised.passes(Current::Tagged(&other)));
        prop_assert!(!revised.passes(Current::Absent));
        prop_assert!(!revised.passes(Current::Untagged));
        let absent = Precondition::of(None);
        prop_assert!(absent.passes(Current::Absent));
        prop_assert!(!absent.passes(Current::Tagged(&mine)));
        prop_assert!(!absent.passes(Current::Untagged));
    }

    /// A reply's `ETag` is read back as the tag written into it.
    #[test]
    fn every_tag_round_trips_through_a_replys_etag(opaque in opaque()) {
        let tag = tag(&opaque);
        let mut headers = HeaderMap::new();
        tag.insert_into(&mut headers);
        prop_assert_eq!(StrongETag::from_reply(&headers), Ok(Some(tag)));
    }

    /// A tag's text is its field form, which parses back as the tag.
    #[test]
    fn every_tags_text_parses_back(opaque in opaque()) {
        let tag = tag(&opaque);
        prop_assert_eq!(tag.to_string().parse::<StrongETag>(), Ok(tag));
    }

    /// Whatever bytes an `If-Match` holds, reading it never panics, debug builds included, and
    /// gives a precondition exactly when they are one strong tag of `%x21 / %x23-7E`.
    #[test]
    fn any_if_match_is_one_strong_tag_or_refused(
        bytes in proptest::collection::vec(field_byte(), 0..24),
    ) {
        let read = Precondition::try_from(&request(&[("if-match", &bytes)]));
        prop_assert_eq!(read.is_ok(), is_one_strong_tag(&bytes), "{:?}: {:?}", String::from_utf8_lossy(&bytes), read);
    }
}

/// What a request may not carry as its precondition, each refused with its reason; SP and HTAB
/// are refused before headers sees them, as headers panics on them in debug builds.
#[rstest]
#[case::neither(&[], PreconditionError::Neither)]
#[case::both(&[("if-match", &b"\"a\""[..]), ("if-none-match", &b"*"[..])], PreconditionError::Both)]
#[case::any_match(&[("if-match", &b"*"[..])], PreconditionError::AnyMatch)]
#[case::a_list(&[("if-match", &b"\"a\", \"b\""[..])], PreconditionError::List)]
#[case::a_repeated_field(&[("if-match", &b"\"a\""[..]), ("if-match", &b"\"b\""[..])], PreconditionError::List)]
#[case::only_commas(&[("if-match", &b" , ,"[..])], PreconditionError::Tag(ETagError::Malformed))]
#[case::a_tag_in_if_none_match(&[("if-none-match", &b"\"a\""[..])], PreconditionError::NotAny)]
#[case::a_list_in_if_none_match(&[("if-none-match", &b"*, \"a\""[..])], PreconditionError::NotAny)]
#[case::weak(&[("if-match", &b"W/\"a\""[..])], PreconditionError::Tag(ETagError::Weak))]
#[case::junk(&[("if-match", &b"junk"[..])], PreconditionError::Tag(ETagError::Malformed))]
#[case::unquoted(&[("if-match", &b"abc"[..])], PreconditionError::Tag(ETagError::Malformed))]
#[case::a_space(&[("if-match", &b"\"a b\""[..])], PreconditionError::Tag(ETagError::Character(b' ')))]
#[case::a_tab(&[("if-match", &b"\"a\tb\""[..])], PreconditionError::Tag(ETagError::Character(b'\t')))]
#[case::obs_text(&[("if-match", &b"\"a\xe9\""[..])], PreconditionError::Tag(ETagError::Character(0xe9)))]
fn a_request_without_exactly_one_strong_if_match_or_if_none_match_any_is_refused(
    #[case] fields: &[(&str, &[u8])],
    #[case] error: PreconditionError,
) {
    assert_eq!(Precondition::try_from(&request(fields)), Err(error));
}

/// Empty list elements are ignored (RFC 9110 §5.6.1.2), and a comma inside a tag is its own.
#[rstest]
#[case::a_trailing_comma(b"\"a\",", "a")]
#[case::empty_elements_around(b" , \"a\" ,, ", "a")]
#[case::a_comma_inside(b"\"a,b\"", "a,b")]
fn an_if_match_with_empty_elements_is_its_one_tag(#[case] field: &[u8], #[case] opaque: &str) {
    assert_eq!(
        Precondition::try_from(&request(&[("if-match", field)])),
        Ok(Precondition::of(Some(tag(opaque))))
    );
    assert_eq!(
        Precondition::try_from(&request(&[("if-none-match", b" , *,")])),
        Ok(Precondition::of(None))
    );
}

#[rstest]
#[case::a_quote("a\"b", b'"')]
#[case::a_space("a b", b' ')]
#[case::a_tab("a\tb", b'\t')]
#[case::delete("a\u{7f}", 0x7f)]
#[case::obs_text("aé", 0xc3)]
fn an_opaque_tag_holds_visible_ascii_but_the_double_quote_alone(
    #[case] opaque: &str,
    #[case] byte: u8,
) {
    assert_eq!(
        StrongETag::from_opaque(opaque.to_owned()),
        Err(ETagError::Character(byte))
    );
}

#[test]
fn a_reply_with_no_etag_has_no_tag_and_one_with_two_is_refused() {
    assert_eq!(StrongETag::from_reply(&HeaderMap::new()), Ok(None));
    let twice = request(&[("etag", b"\"a\""), ("etag", b"\"b\"")]);
    assert_eq!(StrongETag::from_reply(&twice), Err(ETagError::Repeated));
    let weak = request(&[("etag", b"W/\"a\"")]);
    assert_eq!(StrongETag::from_reply(&weak), Err(ETagError::Weak));
}

#[test]
fn a_tag_and_a_precondition_are_written_in_the_fields_form() {
    assert_eq!(tag("9f86").to_string(), "\"9f86\"");
    assert_eq!(tag("").to_string(), "\"\"");
    assert_eq!(
        Precondition::of(Some(tag("9f86"))).to_string(),
        "If-Match: \"9f86\""
    );
    assert_eq!(Precondition::of(None).to_string(), "If-None-Match: *");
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
fn every_error_kind_meets_the_kind_contract() {
    meets_the_kind_contract::<ETagErrorKind>();
    meets_the_kind_contract::<PreconditionErrorKind>();
}

#[test]
fn every_error_kind_has_its_text_form() {
    assert_text_forms::<ETagErrorKind>(&[
        "etag-character",
        "etag-malformed",
        "etag-weak",
        "etag-repeated",
    ]);
    assert_text_forms::<PreconditionErrorKind>(&[
        "precondition-missing",
        "precondition-both",
        "if-match-any",
        "if-match-list",
        "if-none-match-not-any",
        "if-match-tag",
    ]);
}
