// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A reply's attributes, read where the reply enters: each by its kind, with netlink-packet-core's
//! parsers, which check its length as the kernel puts it (`nla_put_u32` and the like, host order).
//! What a reply lacks or holds in a form the reader does not expect is a [`ReplyError`] that names
//! the command and the attribute.

// Production code reads the kernel's replies with checked access; a test's out-of-range index is
// its failure report.
#![cfg_attr(not(test), warn(clippy::indexing_slicing))]

use netlink_packet_core::{
    DecodeError, DefaultNla, NLA_TYPE_MASK, Nla, parse_mac, parse_string, parse_u32,
};
use skein_common::identity::MacAddress;
use thiserror::Error;

use super::Message;

/// The attributes of a reply.
#[derive(Debug)]
pub(in crate::testbed) struct Reader<'m> {
    command: u8,
    attributes: &'m [DefaultNla],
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
            attributes: reply.attributes(),
        })
    }

    /// Whether the attribute `kind` is there: a flag is set.
    pub(in crate::testbed) fn has(&self, kind: u16) -> bool {
        self.attributes.iter().any(|attribute| is(attribute, kind))
    }

    /// The value of the attribute `kind`, if it is there.
    fn value(&self, kind: u16) -> Option<&[u8]> {
        self.attributes
            .iter()
            .find(|attribute| is(attribute, kind))
            .map(DefaultNla::value)
    }

    /// The value of the attribute `kind` as `parse` reads it, if it is there.
    fn read<T>(
        &self,
        kind: u16,
        parse: impl FnOnce(&[u8]) -> Result<T, DecodeError>,
    ) -> Result<Option<T>, ReplyError> {
        self.value(kind)
            .map(|value| parse(value).map_err(|source| self.malformed(kind, value, source)))
            .transpose()
    }

    /// A `u32`.
    pub(in crate::testbed) fn u32(&self, kind: u16) -> Result<Option<u32>, ReplyError> {
        self.read(kind, parse_u32)
    }

    /// A MAC address.
    pub(in crate::testbed) fn address(&self, kind: u16) -> Result<Option<MacAddress>, ReplyError> {
        Ok(self.read(kind, parse_mac)?.map(MacAddress::new))
    }

    /// A string the kernel puts with `nla_put_string`: the text, then its NUL, which
    /// `parse_string` drops.
    pub(in crate::testbed) fn text(&self, kind: u16) -> Result<Option<String>, ReplyError> {
        self.read(kind, parse_string)
    }

    /// What `read` reads of the attribute `kind`, which the reply must have.
    pub(in crate::testbed) fn required<T>(
        &self,
        kind: u16,
        read: impl FnOnce(&Self, u16) -> Result<Option<T>, ReplyError>,
    ) -> Result<T, ReplyError> {
        read(self, kind)?.ok_or(ReplyError::Missing {
            command: self.command,
            attribute: kind,
        })
    }

    /// The attribute `kind`, whose `value` netlink-packet-core's parser refused with `source`.
    const fn malformed(&self, kind: u16, value: &[u8], source: DecodeError) -> ReplyError {
        ReplyError::Malformed {
            command: self.command,
            attribute: kind,
            length: value.len(),
            source,
        }
    }
}

/// Whether `attribute` is of `kind`, whatever its flags: a parsed attribute keeps them in its kind
/// (`NLA_F_NESTED`, which the kernel sets on some nested attributes, `NLA_F_NET_BYTEORDER`).
fn is(attribute: &DefaultNla, kind: u16) -> bool {
    attribute.kind() & NLA_TYPE_MASK == kind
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
    #[error("command {command}'s reply lacks attribute {attribute}")]
    Missing {
        /// The command.
        command: u8,
        /// The attribute.
        attribute: u16,
    },
    /// An attribute of the wrong length or form.
    #[error("command {command}'s attribute {attribute} is malformed ({length} bytes)")]
    Malformed {
        /// The command.
        command: u8,
        /// The attribute.
        attribute: u16,
        /// Its length.
        length: usize,
        /// Why netlink-packet-core's parser refused it.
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
        }
    }
}
