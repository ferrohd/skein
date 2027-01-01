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

/// Compiles only for a [`Kind`]: `const _: () = is_kind::<Label>();` pins that a label enum that
/// is no error's kind keeps the contract too.
pub const fn is_kind<K: Kind>() {}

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
///
/// Nor is an enum that misses one of [`Kind`]'s bounds, here `Hash`:
///
/// ```compile_fail,E0277
/// use skein_common::error::HasKind;
/// use skein_common::name::{TextForm, UnknownName};
///
/// #[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// #[derive(strum::Display, strum::EnumString, strum::IntoStaticStr, strum::VariantArray)]
/// #[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
/// enum GoneKind {
///     #[strum(to_string = "gone")]
///     Gone,
/// }
///
/// impl TextForm for GoneKind {
///     const WHAT: &'static str = "gone kind";
/// }
///
/// #[derive(Debug, thiserror::Error)]
/// #[error("gone")]
/// struct Gone;
///
/// impl HasKind for Gone {
///     type Kind = GoneKind;
///
///     fn kind(&self) -> GoneKind {
///         GoneKind::Gone
///     }
/// }
/// ```
pub trait HasKind: Error {
    /// The error's kinds: every value [`kind`](Self::kind) can return.
    type Kind: Kind;

    /// This error's kind.
    fn kind(&self) -> Self::Kind;
}

/// The kinds of the never type `!`, the error that never happens: none. A work that cannot fail
/// (`Result<(), !>`, a server's `serve`) has an error type with a kind, as a supervisor asks of
/// every task. `!` is no enum of ours, so its kind is this empty one, which carries the text forms
/// `!` cannot derive. (`std::convert::Infallible` is `!`; Skein writes `!`.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoKind {}

impl fmt::Display for NoKind {
    fn fmt(&self, _f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {}
    }
}

impl From<NoKind> for &'static str {
    fn from(kind: NoKind) -> Self {
        match kind {}
    }
}

impl FromStr for NoKind {
    type Err = UnknownName;

    /// No text is one: there is no kind.
    fn from_str(text: &str) -> Result<Self, UnknownName> {
        Err(UnknownName::of::<Self>(text))
    }
}

impl TextForm for NoKind {
    const WHAT: &'static str = "kind of no error";
}

impl VariantArray for NoKind {
    const VARIANTS: &'static [Self] = &[];
}

impl HasKind for ! {
    type Kind = NoKind;

    fn kind(&self) -> NoKind {
        match *self {}
    }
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
