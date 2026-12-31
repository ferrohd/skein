// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A list with at least one element: [`NonEmpty`] is `vec1::Vec1` (ADR-095). It keeps at least one
//! element through every operation, so [`NonEmpty::first`] needs no `Option`, and it reads as a
//! slice. [`both`] combines the errors of two checks.

pub use vec1::Vec1 as NonEmpty;

/// Both values, or every error of the two in order: checks that report all their failures at once.
///
/// # Errors
/// The errors of `a` followed by those of `b`, if either failed.
pub fn both<A, B, E>(
    a: Result<A, NonEmpty<E>>,
    b: Result<B, NonEmpty<E>>,
) -> Result<(A, B), NonEmpty<E>> {
    match (a, b) {
        (Ok(a), Ok(b)) => Ok((a, b)),
        (Err(errors), Ok(_)) | (Ok(_), Err(errors)) => Err(errors),
        (Err(mut errors), Err(more)) => {
            errors.extend(more);
            Err(errors)
        }
    }
}

/// Our cases for the crate (ADR-081): what the code that uses a [`NonEmpty`] relies on.
#[cfg(test)]
mod tests;
