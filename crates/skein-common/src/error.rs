// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An error with its sources on one line, [`ErrorChain`]; and an error's kind, [`HasKind`].

use std::error::Error;
use std::fmt;
use std::iter;

use strum::VariantArray;

/// An error with a stable, low-cardinality kind for logs, status and metrics. The kinds are an
/// enum with a text form (ADR-216, amending ADR-094 item 4), so a counter lists every
/// kind from the start and a match over them is exhaustive; the text is the label.
pub trait HasKind: Error {
    /// The error's kinds: every value [`kind`](Self::kind) can return, with a text form.
    type Kind: Copy + fmt::Debug + fmt::Display + Into<&'static str> + VariantArray + 'static;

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
