// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the word-list grammar: a table of the cases, and a property test against a reference
//! written with `str`'s methods.

use proptest::prelude::*;
use rstest::rstest;

use super::*;

#[rstest]
#[case::a_word("reader", true)]
#[case::words_and_digits("mesh24-reader", true)]
#[case::a_letter("a", true)]
#[case::a_digit("7", true)]
#[case::a_word_led_by_a_digit("24-reader", true)]
#[case::a_word_after_a_dash_led_by_a_digit("reader-2", true)]
#[case::empty("", false)]
#[case::two_words_with_a_space("two words", false)]
#[case::an_uppercase_letter("Reader", false)]
#[case::a_leading_dash("-reader", false)]
#[case::a_trailing_dash("reader-", false)]
#[case::two_dashes("api--server", false)]
#[case::an_underscore("api_server", false)]
#[case::a_letter_past_ascii("rèader", false)]
fn a_word_list_is_lowercase_letters_and_digits_in_words_joined_by_dashes(
    #[case] text: &str,
    #[case] is_one: bool,
) {
    assert_eq!(is_word_list(text.as_bytes()), is_one);
}

/// Whether `text` is a word list, by `str`'s methods: the reference `is_word_list` is held to.
fn is_word_list_by_words(text: &str) -> bool {
    text.split('-').all(|word| {
        !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    })
}

proptest! {
    #[test]
    fn a_word_list_is_exactly_what_its_words_say(
        text in prop_oneof![
            "[a-z0-9]{1,6}(-[a-z0-9]{1,6}){0,3}",
            "[a-z0-9-]{0,12}",
            "[ -~]{0,16}",
            "\\PC{0,8}",
        ]
    ) {
        prop_assert_eq!(is_word_list(text.as_bytes()), is_word_list_by_words(&text));
    }
}
