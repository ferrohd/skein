// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A reply's attributes, read where the reply enters: each by its kind, checked for its length as
//! the kernel puts it (`nla_put_u32` and the like, host order), a nested one as a reader of its own.
//! What a reply lacks or holds in a form the reader does not expect is a [`ReplyError`] that names
//! the command and the attribute.

// Production code reads the kernel's replies with checked access; a test's out-of-range index is
// its failure report.
#![cfg_attr(not(test), warn(clippy::indexing_slicing))]

use std::borrow::Cow;
use std::fmt;

use netlink_packet_core::{
    DecodeError, DefaultNla, NLA_TYPE_MASK, Nla, NlaBuffer, NlasIterator, Parseable,
};
use skein_common::identity::MacAddress;
use thiserror::Error;

use super::{Attribute, Message};

/// The attributes of a reply, or of one of its nested attributes.
#[derive(Debug)]
pub(in crate::testbed) struct Reader<'m> {
    command: u8,
    /// The nested attribute these are in, if they are.
    within: Option<u16>,
    attributes: Cow<'m, [Attribute]>,
}

impl<'m> Reader<'m> {
    /// The attributes of `reply`, which must answer `command`.
    pub(in crate::testbed) fn of<F>(
        reply: &'m Message<F>,
        command: u8,
    ) -> Result<Self, ReplyError> {
        if reply.command() != command {
            return Err(ReplyError::Command {
                expected: command,
                got: reply.command(),
            });
        }
        Ok(Self {
            command,
            within: None,
            attributes: Cow::Borrowed(reply.attributes()),
        })
    }

    /// Whether the attribute `kind` is there: a flag is set.
    pub(in crate::testbed) fn has(&self, kind: u16) -> bool {
        self.attributes.iter().any(|attribute| is(attribute, kind))
    }

    /// The value of the attribute `kind`, if it is there.
    fn value(&self, kind: u16) -> Option<Vec<u8>> {
        self.attributes
            .iter()
            .find(|attribute| is(attribute, kind))
            .map(|attribute| {
                let mut value = vec![0; attribute.value_len()];
                attribute.emit_value(&mut value);
                value
            })
    }

    /// The value of the attribute `kind`, which is `N` bytes long, if it is there.
    fn fixed<const N: usize>(&self, kind: u16) -> Result<Option<[u8; N]>, ReplyError> {
        self.value(kind)
            .map(|value| {
                <[u8; N]>::try_from(value.as_slice()).map_err(|_wrong| self.malformed(kind, &value))
            })
            .transpose()
    }

    /// A `u8`.
    pub(in crate::testbed) fn u8(&self, kind: u16) -> Result<Option<u8>, ReplyError> {
        Ok(self.fixed::<1>(kind)?.map(u8::from_ne_bytes))
    }

    /// An `s8` the kernel puts with `nla_put_u8`, as a signal in dBm.
    pub(in crate::testbed) fn i8(&self, kind: u16) -> Result<Option<i8>, ReplyError> {
        Ok(self.fixed::<1>(kind)?.map(i8::from_ne_bytes))
    }

    /// A `u32`.
    pub(in crate::testbed) fn u32(&self, kind: u16) -> Result<Option<u32>, ReplyError> {
        Ok(self.fixed::<4>(kind)?.map(u32::from_ne_bytes))
    }

    /// A MAC address.
    pub(in crate::testbed) fn address(&self, kind: u16) -> Result<Option<MacAddress>, ReplyError> {
        Ok(self.fixed::<6>(kind)?.map(MacAddress::new))
    }

    /// A string the kernel puts with `nla_put_string`: the text, then its NUL.
    pub(in crate::testbed) fn text(&self, kind: u16) -> Result<Option<String>, ReplyError> {
        self.value(kind)
            .map(|value| {
                let text = value.strip_suffix(&[0]).unwrap_or(&value);
                String::from_utf8(text.to_vec()).map_err(|_not_utf8| self.malformed(kind, &value))
            })
            .transpose()
    }

    /// The attributes nested in the attribute `kind`, if it is there.
    pub(in crate::testbed) fn nested(
        &self,
        kind: u16,
    ) -> Result<Option<Reader<'static>>, ReplyError> {
        self.value(kind)
            .map(|value| {
                let attributes = NlasIterator::new(value.as_slice())
                    .map(|nla| {
                        nla.and_then(|nla: NlaBuffer<&[u8]>| DefaultNla::parse(&nla))
                            .map(Attribute::Other)
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|source| ReplyError::Nested {
                        command: self.command,
                        attribute: kind,
                        source,
                    })?;
                Ok(Reader {
                    command: self.command,
                    within: Some(kind),
                    attributes: Cow::Owned(attributes),
                })
            })
            .transpose()
    }

    /// What `read` reads of the attribute `kind`, which the reply must have.
    pub(in crate::testbed) fn required<T>(
        &self,
        kind: u16,
        read: impl FnOnce(&Self, u16) -> Result<Option<T>, ReplyError>,
    ) -> Result<T, ReplyError> {
        read(self, kind)?.ok_or(ReplyError::Missing {
            command: self.command,
            within: self.within,
            attribute: kind,
        })
    }

    /// The attribute `kind` has a value this code does not know.
    pub(in crate::testbed) const fn unknown(&self, kind: u16) -> ReplyError {
        ReplyError::Value {
            command: self.command,
            within: self.within,
            attribute: kind,
        }
    }

    const fn malformed(&self, kind: u16, value: &[u8]) -> ReplyError {
        ReplyError::Malformed {
            command: self.command,
            within: self.within,
            attribute: kind,
            length: value.len(),
        }
    }
}

/// Whether `attribute` is of `kind`, whatever its flags: a parsed attribute keeps them in its kind
/// (`NLA_F_NESTED`, which the kernel sets on some nested attributes, `NLA_F_NET_BYTEORDER`).
fn is(attribute: &Attribute, kind: u16) -> bool {
    attribute.kind() & NLA_TYPE_MASK == kind
}

/// An attribute, as an error names it: `21.7` for attribute 7 nested in attribute 21.
struct Path(Option<u16>, u16);

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(within) => write!(f, "{within}.{}", self.1),
            None => write!(f, "{}", self.1),
        }
    }
}

/// Why a generic netlink reply is not what the request asked for.
#[derive(Debug, Error)]
pub(crate) enum ReplyError {
    /// A reply to another command.
    #[error("a reply to command {got}, not {expected}")]
    Command {
        /// The command asked.
        expected: u8,
        /// The reply's.
        got: u8,
    },
    /// A reply without an attribute it always has.
    #[error("command {command}'s reply lacks attribute {}", Path(*within, *attribute))]
    Missing {
        /// The command.
        command: u8,
        /// The nested attribute it is in, if it is.
        within: Option<u16>,
        /// The attribute.
        attribute: u16,
    },
    /// An attribute of the wrong length or form.
    #[error("command {command}'s attribute {} is malformed ({length} bytes)", Path(*within, *attribute))]
    Malformed {
        /// The command.
        command: u8,
        /// The nested attribute it is in, if it is.
        within: Option<u16>,
        /// The attribute.
        attribute: u16,
        /// Its length.
        length: usize,
    },
    /// An attribute with a value this code does not know.
    #[error("command {command}'s attribute {} has an unknown value", Path(*within, *attribute))]
    Value {
        /// The command.
        command: u8,
        /// The nested attribute it is in, if it is.
        within: Option<u16>,
        /// The attribute.
        attribute: u16,
    },
    /// A nested attribute whose attributes cannot be read.
    #[error("command {command}'s nested attribute {attribute}")]
    Nested {
        /// The command.
        command: u8,
        /// The attribute.
        attribute: u16,
        /// Why.
        #[source]
        source: DecodeError,
    },
}

impl ReplyError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Command { .. } => "reply-command",
            Self::Missing { .. } => "attribute-missing",
            Self::Malformed { .. } => "attribute-malformed",
            Self::Value { .. } => "attribute-value",
            Self::Nested { .. } => "attribute-nested",
        }
    }
}
