// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the newtype macros, on types of their own: the checks, the errors and their texts,
//! and that deserializing runs the check.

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

#[test]
fn a_ranged_value_is_one_of_its_range() {
    for (n, valid) in [
        (0, false),
        (1, true),
        (9, true),
        (10, false),
        (u8::MAX, false),
    ] {
        assert_eq!(Hops::new(n).map(Hops::get), valid.then_some(n), "{n}");
    }
}

#[test]
fn a_ranged_value_converts_from_its_source_or_says_why_not() {
    for (n, expected) in [
        (1, Ok("1 hops")),
        (9, Ok("9 hops")),
        (0, Err("hops are 1–9, got 0")),
        (10, Err("hops are 1–9, got 10")),
        (256, Err("hops are 1–9, got 256")),
        (-1, Err("hops are 1–9, got -1")),
        (i64::MIN, Err("hops are 1–9, got -9223372036854775808")),
    ] {
        assert_eq!(
            Hops::try_from(n)
                .map(|h| h.to_string())
                .map_err(|e| e.to_string()),
            expected.map(str::to_owned).map_err(str::to_owned),
            "{n}"
        );
    }
}

#[test]
fn a_shared_error_is_built_from_the_value() {
    assert_eq!(Level::try_from(3).map(Level::get), Ok(3));
    assert_eq!(Level::new(3).map(|l| l.to_string()), Some("L3".to_owned()));
    for value in [4, u64::from(u16::MAX) + 1, u64::MAX] {
        assert_eq!(
            Level::try_from(value),
            Err(SharedError {
                what: "level",
                value
            }),
            "{value}"
        );
    }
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

#[test]
fn a_word_name_is_lowercase_words_of_at_most_its_bytes() {
    for (name, valid) in [
        ("relay-7", true),
        ("x", true),
        ("abcdefgh", true),
        ("abcdefghi", false),
        ("", false),
        ("Relay", false),
        ("relay-", false),
        ("-relay", false),
        ("relay--7", false),
        ("relay_7", false),
        ("relay 7", false),
        ("rélay", false),
    ] {
        let tag = Tag::try_from(name.to_owned());
        assert_eq!(
            tag.as_ref().ok().map(Tag::as_str),
            valid.then_some(name),
            "{name:?}"
        );
        assert_eq!(
            tag.as_ref().ok().map(Tag::to_string),
            valid.then(|| name.to_owned()),
            "{name:?}"
        );
        if let Err(error) = tag {
            assert_eq!(
                error.to_string(),
                format!("a tag is lowercase words, at most 8 bytes: {name:?}"),
                "{name:?}"
            );
        }
    }
}

#[test]
fn deserializing_runs_the_check() {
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
    for (result, message) in [
        (
            serde_json::from_str::<Hops>("10").map(|_| ()),
            "hops are 1–9, got 10",
        ),
        (
            serde_json::from_str::<Level>("4").map(|_| ()),
            "level 4 is out of range",
        ),
        (
            serde_json::from_str::<Tag>(r#""Relay""#).map(|_| ()),
            r#"a tag is lowercase words, at most 8 bytes: "Relay""#,
        ),
    ] {
        assert_eq!(
            result.map_err(|e| e.to_string()),
            Err(message.to_owned()),
            "{message}"
        );
    }
}
