// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An error with its sources on one line, [`ErrorChain`]; and an error's kind, [`HasKind`].

use std::error::Error;
use std::fmt;
use std::hash::Hash;
use std::iter;
use std::str::FromStr;

use strum::VariantArray;

use crate::name::{TextForm, UnknownName};

/// An error's kinds (ADR-216, amending ADR-094 item 4): a closed set with one text form
/// each, the label in logs, status and metrics, that prints and parses back (ADR-094), so a counter
/// lists every kind from the start and a match over them is exhaustive. Every type with those
/// traits is one; strum derives them (`EnumDiscriminants` of an error with variants).
pub trait Kind:
    Copy
    + Eq
    + Hash
    + fmt::Debug
    + fmt::Display
    + Into<&'static str>
    + FromStr<Err = UnknownName>
    + TextForm
    + VariantArray
    + 'static
{
}

impl<T> Kind for T where
    T: Copy
        + Eq
        + Hash
        + fmt::Debug
        + fmt::Display
        + Into<&'static str>
        + FromStr<Err = UnknownName>
        + TextForm
        + VariantArray
        + 'static
{
}

/// An error with a stable, low-cardinality [`Kind`] for logs, status and metrics. A string is no
/// kind:
///
/// ```compile_fail,E0277
/// use skein_common::error::HasKind;
///
/// #[derive(Debug, thiserror::Error)]
/// #[error("gone")]
/// struct Gone;
///
/// impl HasKind for Gone {
///     type Kind = &'static str;
///
///     fn kind(&self) -> &'static str {
///         "gone"
///     }
/// }
/// ```
pub trait HasKind: Error {
    /// The error's kinds: every value [`kind`](Self::kind) can return.
    type Kind: Kind;

    /// This error's kind.
    fn kind(&self) -> Self::Kind;
}

/// An error, displayed with each of its sources after it: `a: b: c`, as `anyhow` displays an error
/// with `{:#}`.
#[derive(Debug, Clone, Copy)]
pub struct ErrorChain<'a>(pub &'a (dyn Error + 'static));

impl fmt::Display for ErrorChain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)?;
        for source in iter::successors(self.0.source(), |&error| error.source()) {
            write!(f, ": {source}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
