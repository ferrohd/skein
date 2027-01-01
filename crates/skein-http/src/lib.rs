// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! HTTP's strong entity tags and conditional request fields as Skein's daemons send and check them
//! (ADR-214, ADR-222): a [`StrongETag`], whose opaque-tag this crate checks itself, written and
//! read as a reply's `ETag`, and `POST /apply`'s [`Precondition`], `If-Match` with one strong tag
//! or `If-None-Match: *`.
//!
//! headers 0.4 writes and parses the fields; this crate refuses what headers would let through
//! or panic on: SP and HTAB in a tag (headers takes them in release builds and panics on them in
//! debug builds, `util/entity.rs:217`), obs-text, and an `If-Match` that is no list of tags
//! (hyperium/headers#251, tracked here as #909).

use std::fmt;
use std::str::FromStr;

use headers::{ETag, Header as _, HeaderMapExt as _, IfMatch, IfNoneMatch};
use http::header::{ETAG, IF_MATCH, IF_NONE_MATCH};
use http::{HeaderMap, HeaderValue};
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

#[cfg(any(test, feature = "test-util"))]
pub mod testing;

/// A strong entity tag (RFC 9110 §8.8.3) whose opaque-tag is visible ASCII other than `"`
/// (`%x21 / %x23-7E`): no SP, HTAB or obs-text, which RFC 9110 §5.5 leaves out of new fields. Its
/// text form is the field's, the opaque-tag in double quotes ([`Display`](fmt::Display),
/// [`FromStr`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StrongETag(String);

impl StrongETag {
    /// The strong tag of the opaque-tag `opaque`, without its quotes.
    ///
    /// # Errors
    /// [`ETagError::Character`] for a byte outside `%x21 / %x23-7E`.
    pub fn from_opaque(opaque: String) -> Result<Self, ETagError> {
        check_opaque(opaque.as_bytes())?;
        Ok(Self(opaque))
    }

    /// The opaque-tag, without its quotes.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Writes the tag into a reply's `headers` as its `ETag`, replacing any there.
    pub fn insert_into(&self, headers: &mut HeaderMap) {
        headers.typed_insert(self.etag());
    }

    /// The tag of a reply's `ETag`, or none where it has none.
    ///
    /// # Errors
    /// [`ETagError::Repeated`] for more than one `ETag`; else those of a field value's tag
    /// (`TryFrom<&HeaderValue>`).
    pub fn from_reply(headers: &HeaderMap) -> Result<Option<Self>, ETagError> {
        let mut values = headers.get_all(ETAG).iter();
        match (values.next(), values.next()) {
            (None, _) => Ok(None),
            (Some(value), None) => Self::try_from(value).map(Some),
            (Some(_), Some(_)) => Err(ETagError::Repeated),
        }
    }

    /// The tag as headers' typed value.
    #[expect(
        clippy::expect_used,
        reason = "a checked opaque-tag in double quotes is an entity-tag (RFC 9110 §8.8.3), which \
                  the property tests over every tag check"
    )]
    fn etag(&self) -> ETag {
        self.to_string()
            .parse()
            .expect("a checked opaque-tag in double quotes is an entity tag")
    }

    /// The strong tag of the field value `field`, an entity tag in its field form: this crate's
    /// check of SP and HTAB first, as headers panics on them in debug builds, then headers' parse,
    /// then the opaque-tag's check.
    fn parse_field(field: &[u8]) -> Result<Self, ETagError> {
        if let Some(&byte) = field.iter().find(|&&byte| byte == b' ' || byte == b'\t') {
            return Err(ETagError::Character(byte));
        }
        let value = HeaderValue::from_bytes(field)
            .ok()
            .ok_or(ETagError::Malformed)?;
        let tag = ETag::decode(&mut std::iter::once(&value))
            .ok()
            .ok_or(ETagError::Malformed)?;
        if tag.is_weak() {
            return Err(ETagError::Weak);
        }
        let opaque = field
            .strip_prefix(b"\"")
            .and_then(|rest| rest.strip_suffix(b"\""))
            .ok_or(ETagError::Malformed)?;
        check_opaque(opaque)?;
        // ASCII, as checked: UTF-8 always.
        String::from_utf8(opaque.to_vec())
            .ok()
            .map(Self)
            .ok_or(ETagError::Malformed)
    }
}

impl TryFrom<&HeaderValue> for StrongETag {
    type Error = ETagError;

    /// The strong tag a field value holds, as `ETag` has it.
    ///
    /// # Errors
    /// [`ETagError::Character`] for a byte an opaque-tag may not hold here,
    /// [`ETagError::Malformed`] for no entity tag, [`ETagError::Weak`] for a weak one.
    fn try_from(value: &HeaderValue) -> Result<Self, Self::Error> {
        Self::parse_field(value.as_bytes())
    }
}

impl FromStr for StrongETag {
    type Err = ETagError;

    /// The strong tag of its field form, `"…"`, by the path of `TryFrom<&HeaderValue>`.
    fn from_str(field: &str) -> Result<Self, Self::Err> {
        Self::parse_field(field.as_bytes())
    }
}

impl fmt::Display for StrongETag {
    /// The field's form: the opaque-tag in double quotes.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"{}\"", self.0)
    }
}

/// Checks that every byte of `opaque` is an opaque-tag's: `%x21 / %x23-7E` (RFC 9110 §8.8.3).
fn check_opaque(opaque: &[u8]) -> Result<(), ETagError> {
    match opaque
        .iter()
        .find(|&&byte| byte != 0x21 && !(0x23..=0x7e).contains(&byte))
    {
        Some(&byte) => Err(ETagError::Character(byte)),
        None => Ok(()),
    }
}

/// Why a value is no [`StrongETag`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(ETagErrorKind),
    derive(Hash, Display, EnumString, IntoStaticStr, VariantArray),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of an [`ETagError`]. The text form is its label (ADR-216)."
)]
pub enum ETagError {
    /// A byte an opaque-tag may not hold here: SP, HTAB, `"`, a control or obs-text (RFC 9110
    /// §8.8.3, §5.5).
    #[error("the byte {0:#04x}, which an opaque-tag may not hold")]
    #[strum_discriminants(strum(to_string = "etag-character"))]
    Character(u8),
    /// No entity tag: no double quotes around it, or text beside them.
    #[error("no entity tag")]
    #[strum_discriminants(strum(to_string = "etag-malformed"))]
    Malformed,
    /// A weak tag, which `If-Match` never matches (RFC 9110 §13.1.1).
    #[error("a weak entity tag")]
    #[strum_discriminants(strum(to_string = "etag-weak"))]
    Weak,
    /// More than one `ETag` in a reply.
    #[error("more than one ETag")]
    #[strum_discriminants(strum(to_string = "etag-repeated"))]
    Repeated,
}

impl TextForm for ETagErrorKind {
    const WHAT: &'static str = "entity tag error";
}

impl ETagError {
    /// Stable, low-cardinality label for logs, status and metrics (ADR-216): its strum
    /// discriminant.
    #[must_use]
    pub fn kind(&self) -> ETagErrorKind {
        self.into()
    }
}

/// The file a precondition is checked against (RFC 9110 §13.1.1, §13.1.2): none, one with its
/// tag, or one without a tag, which `If-Match` never matches and which exists for
/// `If-None-Match: *`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Current<'a> {
    /// There is no file.
    Absent,
    /// The file has this tag.
    Tagged(&'a StrongETag),
    /// There is a file, with no tag: one that cannot be read.
    Untagged,
}

/// `POST /apply`'s precondition (ADR-182 item 4, ADR-222): `If-Match` with the strong tag of the
/// file a draft was made from, or `If-None-Match: *` where there was none (RFC 9110 §13.1.1,
/// §13.1.2), so a draft made from a state another client has since changed is refused. Its text
/// form is the field's, for a log of a refusal (412).
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use]
pub struct Precondition(Option<StrongETag>);

impl Precondition {
    /// The precondition of a draft made from a state whose file has the tag `current`, or none.
    pub const fn of(current: Option<StrongETag>) -> Self {
        Self(current)
    }

    /// Writes the precondition into a request's `headers`, replacing both fields.
    pub fn insert_into(&self, headers: &mut HeaderMap) {
        headers.remove(IF_MATCH);
        headers.remove(IF_NONE_MATCH);
        match &self.0 {
            Some(tag) => headers.typed_insert(IfMatch::from(tag.etag())),
            None => headers.typed_insert(IfNoneMatch::any()),
        }
    }

    /// Whether `current` is the file the draft was made from: the same strong tag for `If-Match`
    /// (compared strongly, RFC 9110 §13.1.1), no file at all for `If-None-Match: *` (§13.1.2).
    #[must_use]
    pub fn passes(&self, current: Current<'_>) -> bool {
        match (&self.0, current) {
            (Some(tag), Current::Tagged(current)) => tag == current,
            (None, Current::Absent) => true,
            (Some(_), Current::Absent | Current::Untagged)
            | (None, Current::Tagged(_) | Current::Untagged) => false,
        }
    }
}

impl TryFrom<&HeaderMap> for Precondition {
    type Error = PreconditionError;

    /// The precondition a request's `headers` carry: exactly one `If-Match` with one strong tag,
    /// or `If-None-Match: *`, empty list elements ignored (RFC 9110 §5.6.1.2).
    ///
    /// # Errors
    /// [`PreconditionError`] for neither field, both, `If-Match: *`, a list or a repeated field,
    /// `If-None-Match` other than `*`, or a tag that is no [`StrongETag`].
    fn try_from(headers: &HeaderMap) -> Result<Self, Self::Error> {
        let if_match: Vec<&HeaderValue> = headers.get_all(IF_MATCH).iter().collect();
        let if_none_match: Vec<&HeaderValue> = headers.get_all(IF_NONE_MATCH).iter().collect();
        match (if_match.as_slice(), if_none_match.as_slice()) {
            ([], []) => Err(PreconditionError::Neither),
            ([_, ..], [_, ..]) => Err(PreconditionError::Both),
            ([value], []) => match elements(value.as_bytes()).as_slice() {
                [] => Err(PreconditionError::Tag(ETagError::Malformed)),
                [b"*"] => Err(PreconditionError::AnyMatch),
                [element] => StrongETag::parse_field(element)
                    .map(|tag| Self(Some(tag)))
                    .map_err(PreconditionError::Tag),
                [_, _, ..] => Err(PreconditionError::List),
            },
            ([_, _, ..], []) => Err(PreconditionError::List),
            ([], [value]) => match elements(value.as_bytes()).as_slice() {
                [b"*"] => Ok(Self(None)),
                _ => Err(PreconditionError::NotAny),
            },
            ([], [_, _, ..]) => Err(PreconditionError::NotAny),
        }
    }
}

impl fmt::Display for Precondition {
    /// The field as a client sends it: `If-Match: "…"` or `If-None-Match: *`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(tag) => write!(f, "If-Match: {tag}"),
            None => f.write_str("If-None-Match: *"),
        }
    }
}

/// The elements of a field value's comma-separated list (RFC 9110 §5.6.1): split at the commas
/// outside double quotes, as a comma inside them is an opaque-tag's, each trimmed of its optional
/// whitespace, and the empty ones left out, as a recipient must (§5.6.1.2).
fn elements(value: &[u8]) -> Vec<&[u8]> {
    let mut quoted = false;
    value
        .split(|&byte| {
            if byte == b'"' {
                quoted = !quoted;
            }
            byte == b',' && !quoted
        })
        .map(<[u8]>::trim_ascii)
        .filter(|element| !element.is_empty())
        .collect()
}

/// Why a request's fields are no [`Precondition`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(PreconditionErrorKind),
    derive(Hash, Display, EnumString, IntoStaticStr, VariantArray),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`PreconditionError`]. The text form is its label (ADR-216)."
)]
pub enum PreconditionError {
    /// Neither `If-Match` nor `If-None-Match`.
    #[error("neither If-Match nor If-None-Match")]
    #[strum_discriminants(strum(to_string = "precondition-missing"))]
    Neither,
    /// Both fields.
    #[error("both If-Match and If-None-Match")]
    #[strum_discriminants(strum(to_string = "precondition-both"))]
    Both,
    /// `If-Match: *`, which any file passes.
    #[error("If-Match: *")]
    #[strum_discriminants(strum(to_string = "if-match-any"))]
    AnyMatch,
    /// More than one tag in `If-Match`, or the field repeated.
    #[error("more than one tag in If-Match")]
    #[strum_discriminants(strum(to_string = "if-match-list"))]
    List,
    /// `If-None-Match` other than `*`.
    #[error("If-None-Match other than *")]
    #[strum_discriminants(strum(to_string = "if-none-match-not-any"))]
    NotAny,
    /// `If-Match`'s tag is no strong tag.
    #[error("If-Match's tag")]
    #[strum_discriminants(strum(to_string = "if-match-tag"))]
    Tag(#[source] ETagError),
}

impl TextForm for PreconditionErrorKind {
    const WHAT: &'static str = "precondition error";
}

impl PreconditionError {
    /// Stable, low-cardinality label for logs, status and metrics (ADR-216): its strum
    /// discriminant.
    #[must_use]
    pub fn kind(&self) -> PreconditionErrorKind {
        self.into()
    }
}

#[cfg(test)]
mod tests;
