// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use std::iter;

use proptest::prelude::*;
use proptest::sample::Index;

use super::FlowName;

impl FlowName {
    /// The name.
    #[must_use]
    pub(crate) const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

/// A word list as every name is: lowercase letters and digits in words joined by single hyphens.
/// Half run to about 500 bytes, past each name's longest; half are 248 to 258 bytes long, so each
/// name's limit (251 or 255 bytes) and the lengths beside it come up under any seed.
pub(in crate::scenario) fn word_list() -> impl Strategy<Value = String> {
    prop_oneof![
        joined_words(),
        (joined_words(), 248_usize..=258).prop_map(|(name, len)| of_length(name, len)),
    ]
}

/// Up to 39 words of lowercase letters and digits, joined by single hyphens.
fn joined_words() -> impl Strategy<Value = String> {
    prop::collection::vec("[a-z0-9]{1,12}", 1..40).prop_map(|words| words.join("-"))
}

/// A word list cut or stretched to `len` bytes, still a word list: a hyphen the cut leaves last
/// becomes a letter, and the last word is stretched with letters.
fn of_length(mut name: String, len: usize) -> String {
    name.truncate(len);
    if name.ends_with('-') {
        name.pop();
        name.push('x');
    }
    let short = len.saturating_sub(name.len());
    name.extend(iter::repeat_n('x', short));
    name
}

/// A word list broken one way: a character no word holds somewhere in it (a capital, a space,
/// punctuation, a control character, a letter beyond ASCII), a hyphen at an end, or two hyphens
/// in a row.
pub(in crate::scenario) fn broken_word_list() -> impl Strategy<Value = String> {
    let stray = any::<char>().prop_filter("a character no word holds", |&c| {
        !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    });
    (word_list(), any::<Index>(), stray, 0..4_u8).prop_map(|(name, at, stray, how)| {
        let at = at.index(name.len().saturating_add(1));
        match how {
            0 => format!("{}{stray}{}", &name[..at], &name[at..]),
            1 => format!("-{name}"),
            2 => format!("{name}-"),
            _ => format!("{name}--{name}"),
        }
    })
}
