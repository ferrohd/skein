// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A strong entity tag, the revision a conditional request names: [`StrongETag`], on the `headers`
//! crate's typed `ETag` (ADR-214).

use std::str::FromStr;

use headers::{ETag, IfMatch};
use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// A strong entity tag (RFC 9110 §8.8.3), as radiod's revisions are (ADR-182 item 4). `If-Match`
/// compares strongly, so only a strong tag makes a conditional POST that is sent again after a
/// lost reply get 412 instead of running twice (ADR-207). Not `*`, which matches anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StrongETag(ETag);

impl StrongETag {
    /// The `If-Match` of this tag.
    pub(crate) fn if_match(&self) -> IfMatch {
        IfMatch::from(self.0.clone())
    }
}

impl TryFrom<ETag> for StrongETag {
    type Error = ETagError;

    fn try_from(tag: ETag) -> Result<Self, ETagError> {
        if tag.is_weak() {
            Err(ETagError::Weak)
        } else {
            Ok(Self(tag))
        }
    }
}

impl FromStr for StrongETag {
    type Err = ETagError;

    /// `"…"`, the quoted opaque tag.
    fn from_str(text: &str) -> Result<Self, ETagError> {
        text.parse::<ETag>()
            .map_err(|_invalid| ETagError::Malformed)
            .and_then(Self::try_from)
    }
}

impl From<StrongETag> for ETag {
    fn from(tag: StrongETag) -> Self {
        tag.0
    }
}

/// Why a text or a header is no strong entity tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(ETagErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of an [`ETagError`]: its label in logs."
)]
pub enum ETagError {
    /// It is no entity tag: not a quoted string of tag characters. The `headers` crate's error
    /// says nothing more (`InvalidETag` holds nothing).
    #[error("malformed entity tag")]
    #[strum_discriminants(strum(to_string = "malformed-entity-tag"))]
    Malformed,
    /// It is weak (`W/"…"`), which `If-Match` never matches.
    #[error("weak entity tag")]
    #[strum_discriminants(strum(to_string = "weak-entity-tag"))]
    Weak,
}

impl TextForm for ETagErrorKind {
    const WHAT: &'static str = "entity tag error";
}

impl HasKind for ETagError {
    type Kind = ETagErrorKind;

    fn kind(&self) -> ETagErrorKind {
        match self {
            Self::Malformed => ETagErrorKind::Malformed,
            Self::Weak => ETagErrorKind::Weak,
        }
    }
}

#[cfg(test)]
mod tests;
