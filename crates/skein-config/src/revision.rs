// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `node.toml`'s revision (ADR-182 item 4), taken by [`load`](crate::load) from the bytes it reads.

use std::fmt;
use std::str::FromStr;

use hex::FromHexError;
use sha2::{Digest, Sha256};
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// `node.toml`'s revision (ADR-182 item 4): the SHA-256 of its bytes, whatever they hold. The same
/// file has the same revision after a restart of radiod, so a client's `If-Match` outlives one; its
/// text is the digest's 64 lowercase hex digits ([`Display`](fmt::Display), [`FromStr`]), which an
/// API body carries and a client sends back (07 §7.6).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision([u8; 32]);

impl Revision {
    /// The revision of the file whose bytes are `bytes`.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(Sha256::digest(bytes).into())
    }
}

impl fmt::Display for Revision {
    /// The digest's 64 lowercase hex digits.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl fmt::Debug for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Revision({self})")
    }
}

impl FromStr for Revision {
    type Err = RevisionError;

    /// The revision whose text is `text`, as [`Display`](fmt::Display) writes it: the digest's
    /// lowercase hex digits, and nothing else.
    ///
    /// # Errors
    /// [`RevisionError::Character`] for a character that is no lowercase hex digit,
    /// [`RevisionError::Length`] for other than a digest's count of them.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if let Some(character) = text
            .chars()
            .find(|character| !matches!(character, '0'..='9' | 'a'..='f'))
        {
            return Err(RevisionError::Character(character));
        }
        let mut revision = Self(Default::default());
        match hex::decode_to_slice(text, &mut revision.0) {
            Ok(()) => Ok(revision),
            Err(FromHexError::InvalidHexCharacter { c, .. }) => Err(RevisionError::Character(c)),
            Err(FromHexError::OddLength | FromHexError::InvalidStringLength) => {
                Err(RevisionError::Length(text.len()))
            }
        }
    }
}

/// A text that is no [`Revision`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(RevisionErrorKind),
    derive(Hash, Display, EnumString, IntoStaticStr, VariantArray),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`RevisionError`]. The text form is its label (ADR-216)."
)]
pub enum RevisionError {
    /// A character that is no lowercase hex digit.
    #[error("the character {0:?}, which is no lowercase hex digit")]
    #[strum_discriminants(strum(to_string = "revision-character"))]
    Character(char),
    /// Other than a SHA-256 digest's count of hex digits.
    #[error("{0} hex digits, not a SHA-256 digest's")]
    #[strum_discriminants(strum(to_string = "revision-length"))]
    Length(usize),
}

impl TextForm for RevisionErrorKind {
    const WHAT: &'static str = "revision error";
}

impl RevisionError {
    /// Stable, low-cardinality label for logs, status and metrics (ADR-216): its strum
    /// discriminant.
    #[must_use]
    pub fn kind(&self) -> RevisionErrorKind {
        self.into()
    }
}

#[cfg(test)]
mod tests;
