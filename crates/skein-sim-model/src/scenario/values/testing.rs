// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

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

/// A word list as every name is: lowercase letters and digits in words joined by single hyphens,
/// up to about 500 bytes, so past each name's longest.
pub(in crate::scenario) fn word_list() -> impl Strategy<Value = String> {
    prop::collection::vec("[a-z0-9]{1,12}", 1..40).prop_map(|words| words.join("-"))
}

/// A word list broken one way: a byte no word holds somewhere in it, a hyphen at an end, or two
/// hyphens in a row.
pub(in crate::scenario) fn broken_word_list() -> impl Strategy<Value = String> {
    let stray = "[A-Z_ ./]";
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
