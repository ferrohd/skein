// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Text forms of enums (AGENTS.md "Enums with a text form", ADR-094): strum derives parsing
//! (`EnumString`) and printing (`Display`, `IntoStaticStr`) from each variant's `to_string`
//! attribute, the one list of names, and `VariantArray` lists the variants for the round-trip
//! tests. A failed parse is an [`UnknownName`] that says what was being parsed ([`TextForm`]).
//! Other crates' enums use the same: [`UnknownName::of`], [`TextForm`], and in tests
//! `testing::assert_text_forms` (feature `test-util`).
//!
//! And the one grammar of a name made of lowercase words, [`is_word_list`]: a task's name, a
//! scenario's and its parts'.

use thiserror::Error;

/// A name that is not one of an enum's text forms.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown {what} {name:?}")]
pub struct UnknownName {
    what: &'static str,
    name: String,
}

impl UnknownName {
    /// `name` is not a `T`: strum's `parse_err_fn` of every enum with a text form.
    #[must_use]
    pub fn of<T: TextForm>(name: &str) -> Self {
        Self {
            what: T::WHAT,
            name: name.to_owned(),
        }
    }
}

/// An enum with a text form.
pub trait TextForm {
    /// What its values are, in [`UnknownName`]: `unknown mounting "x"`.
    const WHAT: &'static str;
}

/// Whether `bytes` is a word list: words of lowercase ASCII letters and digits, joined by single
/// `-`s. No word is empty, so a list is not empty and has no leading, trailing or double `-`; a
/// word may start with a digit (`24-reader`), as scenario names do (owner decision of 2027-01-01,
/// #1007). Safe in a path, a span field and a label, and read the same everywhere. A `const fn`,
/// so a name that is a literal is checked at compile time (skein-runtime's `TaskName`).
#[must_use]
pub const fn is_word_list(bytes: &[u8]) -> bool {
    match after_word(bytes) {
        Some([]) => true,
        Some([b'-', rest @ ..]) => is_word_list(rest),
        Some(_) | None => false,
    }
}

/// What follows the word at the start of `bytes`, or none without one.
const fn after_word(bytes: &[u8]) -> Option<&[u8]> {
    match bytes {
        [b'a'..=b'z' | b'0'..=b'9', rest @ ..] => Some(after_letters_and_digits(rest)),
        _ => None,
    }
}

/// What follows the lowercase letters and digits at the start of `bytes`.
const fn after_letters_and_digits(bytes: &[u8]) -> &[u8] {
    match bytes {
        [b'a'..=b'z' | b'0'..=b'9', rest @ ..] => after_letters_and_digits(rest),
        _ => bytes,
    }
}

#[cfg(test)]
mod tests;
