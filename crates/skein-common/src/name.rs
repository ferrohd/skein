// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Text forms of enums: each enum keeps one list of variants that drives parsing and printing
//! (AGENTS.md "Enums with a text form").

use thiserror::Error;

/// A name that is not one of an enum's text forms.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown {what} {name:?}")]
pub struct UnknownName {
    what: &'static str,
    name: String,
}

/// Parses `name` against the text forms of `all`.
pub(crate) fn parse_name<T: Copy>(
    what: &'static str,
    all: &[T],
    as_str: fn(T) -> &'static str,
    name: &str,
) -> Result<T, UnknownName> {
    all.iter()
        .copied()
        .find(|&v| as_str(v) == name)
        .ok_or_else(|| UnknownName {
            what,
            name: name.to_owned(),
        })
}
