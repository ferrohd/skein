// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Text forms of enums (AGENTS.md "Enums with a text form", ADR-094): strum derives parsing
//! (`EnumString`) and printing (`Display`, `IntoStaticStr`) from each variant's `to_string`
//! attribute, the one list of names, and `VariantArray` lists the variants for the round-trip
//! tests. A failed parse is an [`UnknownName`] that says what was being parsed ([`TextForm`]).
//! Other crates' enums use the same: [`UnknownName::of`], [`TextForm`], and in tests
//! `testing::assert_text_forms` (feature `test-util`).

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
