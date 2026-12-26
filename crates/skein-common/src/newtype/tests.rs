// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the newtype macros, on types of their own: the checks, the errors and their texts,
//! and that deserializing runs the check.

use rstest::rstest;
use thiserror::Error;

/// The fewest hops of the test type.
const HOPS_MIN: u8 = 1;
/// The most hops of the test type.
const HOPS_MAX: u8 = 9;

crate::ranged! {
    /// A count of hops, 1–9.
    struct Hops(u8): HOPS_MIN..=HOPS_MAX, display "{} hops";
    /// The count.
    const fn get;
    /// A count of hops outside 1–9.
    #[error("hops are {HOPS_MIN}–{HOPS_MAX}, got {0}")]
    struct HopsError(i64);
}

/// An error that two types share.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{what} {value} is out of range")]
struct SharedError {
    what: &'static str,
    value: u64,
}

crate::ranged! {
    /// A level, 0–3.
    struct Level(u16): 0..=3, display "L{}";
    /// The level.
    const fn get;
    TryFrom<u64, Error = SharedError> = |value| SharedError { what: "level", value };
}

/// The longest tag, bytes.
const TAG_MAX_BYTES: usize = 8;

crate::word_name! {
    /// A tag: lowercase words, at most 8 bytes.
    struct Tag(String): len <= TAG_MAX_BYTES;
    fn as_str;
    /// A tag that is not a lowercase, hyphenated word list of at most 8 bytes.
    #[error("a tag is lowercase words, at most {TAG_MAX_BYTES} bytes: {0:?}")]
    struct TagError(String);
}

#[rstest]
#[case::below_the_range(0, false)]
#[case::the_first(1, true)]
#[case::the_last(9, true)]
#[case::above_the_range(10, false)]
#[case::the_largest_u8(u8::MAX, false)]
fn a_ranged_value_is_one_of_its_range(#[case] n: u8, #[case] valid: bool) {
    assert_eq!(Hops::new(n).map(Hops::get), valid.then_some(n));
}

#[rstest]
#[case::the_first(1, Ok("1 hops"))]
#[case::the_last(9, Ok("9 hops"))]
#[case::below_the_range(0, Err("hops are 1–9, got 0"))]
#[case::above_the_range(10, Err("hops are 1–9, got 10"))]
#[case::above_a_u8(256, Err("hops are 1–9, got 256"))]
#[case::negative(-1, Err("hops are 1–9, got -1"))]
#[case::the_smallest_i64(i64::MIN, Err("hops are 1–9, got -9223372036854775808"))]
fn a_ranged_value_converts_from_its_source_or_says_why_not(
    #[case] n: i64,
    #[case] expected: Result<&str, &str>,
) {
    assert_eq!(
        Hops::try_from(n)
            .map(|h| h.to_string())
            .map_err(|e| e.to_string()),
        expected.map(str::to_owned).map_err(str::to_owned)
    );
}

#[test]
fn a_type_with_a_shared_error_takes_its_range() {
    assert_eq!(Level::try_from(3).map(Level::get), Ok(3));
    assert_eq!(Level::new(3).map(|l| l.to_string()), Some("L3".to_owned()));
}

#[rstest]
#[case::above_the_range(4)]
#[case::above_a_u16(u64::from(u16::MAX) + 1)]
#[case::the_largest_u64(u64::MAX)]
fn a_shared_error_is_built_from_the_value(#[case] value: u64) {
    assert_eq!(
        Level::try_from(value),
        Err(SharedError {
            what: "level",
            value
        })
    );
}

#[test]
fn a_constant_is_its_value() {
    const SIX: Hops = Hops::constant(6);
    assert_eq!(Some(SIX), Hops::new(6));
}

#[test]
#[should_panic(expected = "Hops must be HOPS_MIN..=HOPS_MAX")]
fn a_constant_out_of_range_panics() {
    let _ = Hops::constant(10);
}

#[rstest]
#[case::two_words("relay-7", true)]
#[case::one_letter("x", true)]
#[case::the_most_bytes("abcdefgh", true)]
#[case::a_byte_too_many("abcdefghi", false)]
#[case::empty("", false)]
#[case::uppercase("Relay", false)]
#[case::a_trailing_hyphen("relay-", false)]
#[case::a_leading_hyphen("-relay", false)]
#[case::two_hyphens("relay--7", false)]
#[case::an_underscore("relay_7", false)]
#[case::a_space("relay 7", false)]
#[case::a_letter_outside_ascii("rélay", false)]
fn a_word_name_is_lowercase_words_of_at_most_its_bytes(#[case] name: &str, #[case] valid: bool) {
    let tag = Tag::try_from(name.to_owned());
    assert_eq!(tag.as_ref().ok().map(Tag::as_str), valid.then_some(name));
    assert_eq!(
        tag.as_ref().ok().map(Tag::to_string),
        valid.then(|| name.to_owned())
    );
    if let Err(error) = tag {
        assert_eq!(
            error.to_string(),
            format!("a tag is lowercase words, at most 8 bytes: {name:?}")
        );
    }
}

#[test]
fn deserializing_keeps_a_valid_value() {
    assert_eq!(
        serde_json::from_str::<Hops>("9").map(Hops::get).ok(),
        Some(9)
    );
    assert_eq!(
        serde_json::from_str::<Level>("3").map(Level::get).ok(),
        Some(3)
    );
    assert_eq!(
        serde_json::from_str::<Tag>(r#""relay-7""#)
            .ok()
            .as_ref()
            .map(Tag::as_str),
        Some("relay-7")
    );
}

#[rstest]
#[case::a_ranged_value(serde_json::from_str::<Hops>("10").map(|_| ()), "hops are 1–9, got 10")]
#[case::a_shared_error(serde_json::from_str::<Level>("4").map(|_| ()), "level 4 is out of range")]
#[case::a_word_name(
    serde_json::from_str::<Tag>(r#""Relay""#).map(|_| ()),
    r#"a tag is lowercase words, at most 8 bytes: "Relay""#
)]
fn deserializing_runs_the_check(
    #[case] result: Result<(), serde_json::Error>,
    #[case] message: &str,
) {
    assert_eq!(result.map_err(|e| e.to_string()), Err(message.to_owned()));
}
