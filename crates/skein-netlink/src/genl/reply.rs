// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A reply's attributes, read where the reply enters: each by its kind, with netlink-packet-core's
//! parsers, which check its length as the kernel puts it (`nla_put_u32` and the like, host order).
//! What a reply lacks or holds in a form the reader does not expect is a [`ReplyError`] that names
//! the command and the attribute by their C names, as the family's header does.

use netlink_packet_core::{
    DecodeError, DefaultNla, NLA_TYPE_MASK, Nla, parse_mac, parse_string, parse_u32,
};
use skein_common::error::HasKind;
use skein_common::identity::MacAddress;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::{AttributeType, CName, Command, Message};

/// The attributes of a reply of the family `F`, read by `F`'s attribute types.
#[derive(Debug)]
pub(crate) struct Reader<'m, F> {
    command: Command<F>,
    attributes: &'m [DefaultNla],
}

impl<'m, F> Reader<'m, F> {
    /// The attributes of `reply`, which must answer `command`.
    pub(crate) fn of(reply: &'m Message<F>, command: Command<F>) -> Result<Self, ReplyError> {
        if reply.command() != command.number() {
            return Err(ReplyError::Command {
                expected: command.name(),
                got: reply.command(),
            });
        }
        Ok(Self {
            command,
            attributes: reply.attributes(),
        })
    }

    /// Whether the attribute `kind` is there: a flag is set.
    pub(crate) fn has(&self, kind: AttributeType<F>) -> bool {
        self.attributes.iter().any(|attribute| is(attribute, kind))
    }

    /// The value of the attribute `kind`, if it is there.
    fn value(&self, kind: AttributeType<F>) -> Option<&[u8]> {
        self.attributes
            .iter()
            .find(|attribute| is(attribute, kind))
            .map(DefaultNla::value)
    }

    /// The value of the attribute `kind` as `parse` reads it, if it is there.
    fn read<T>(
        &self,
        kind: AttributeType<F>,
        parse: impl FnOnce(&[u8]) -> Result<T, DecodeError>,
    ) -> Result<Option<T>, ReplyError> {
        self.value(kind)
            .map(|value| parse(value).map_err(|source| self.malformed(kind, value, source)))
            .transpose()
    }

    /// A `u32`.
    pub(crate) fn u32(&self, kind: AttributeType<F>) -> Result<Option<u32>, ReplyError> {
        self.read(kind, parse_u32)
    }

    /// A MAC address.
    pub(crate) fn address(&self, kind: AttributeType<F>) -> Result<Option<MacAddress>, ReplyError> {
        Ok(self.read(kind, parse_mac)?.map(MacAddress::new))
    }

    /// A string the kernel puts with `nla_put_string`: the text, then its NUL, which
    /// `parse_string` drops.
    pub(crate) fn text(&self, kind: AttributeType<F>) -> Result<Option<String>, ReplyError> {
        self.read(kind, parse_string)
    }

    /// What `read` reads of the attribute `kind`, which the reply must have.
    pub(crate) fn required<T>(
        &self,
        kind: AttributeType<F>,
        read: impl FnOnce(&Self, AttributeType<F>) -> Result<Option<T>, ReplyError>,
    ) -> Result<T, ReplyError> {
        read(self, kind)?.ok_or(ReplyError::Missing {
            command: self.command.name(),
            attribute: kind.name(),
        })
    }

    /// The attribute `kind`, whose `value` netlink-packet-core's parser refused with `source`.
    const fn malformed(
        &self,
        kind: AttributeType<F>,
        value: &[u8],
        source: DecodeError,
    ) -> ReplyError {
        ReplyError::Malformed(MalformedAttribute {
            command: self.command.name(),
            attribute: kind.name(),
            length: value.len(),
            source,
        })
    }
}

/// Whether `attribute` is of `kind`, whatever its flags: a parsed attribute keeps them in its kind
/// (`NLA_F_NESTED`, which the kernel sets on some nested attributes, `NLA_F_NET_BYTEORDER`).
fn is<F>(attribute: &DefaultNla, kind: AttributeType<F>) -> bool {
    attribute.kind() & NLA_TYPE_MASK == kind.number()
}

/// Why a generic netlink reply is not what the request asked for.
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(ReplyErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`ReplyError`], without its command and attribute: its label in logs and \
           metrics (ADR-216)."
)]
pub enum ReplyError {
    /// A reply to another command.
    #[error("a reply to command {got}, not {expected}")]
    #[strum_discriminants(strum(to_string = "reply-command"))]
    Command {
        /// The command asked.
        expected: CName,
        /// The reply's, by its number: one the reader does not know, a later kernel's among them,
        /// has no name here.
        got: u8,
    },
    /// A reply without an attribute it always has.
    #[error("{command}'s reply lacks {attribute}")]
    #[strum_discriminants(strum(to_string = "reply-attribute-missing"))]
    Missing {
        /// The command.
        command: CName,
        /// The attribute.
        attribute: CName,
    },
    /// An attribute of the wrong length or form.
    #[error(transparent)]
    #[strum_discriminants(strum(to_string = "reply-attribute-malformed"))]
    Malformed(MalformedAttribute),
}

/// An attribute of a reply in the wrong length or form: netlink-packet-core's reason is only ever
/// its source, as the log shows it and a caller may downcast it.
#[derive(Debug, Error)]
#[error("{command}'s {attribute} is malformed ({length} bytes)")]
pub struct MalformedAttribute {
    /// The command.
    command: CName,
    /// The attribute.
    attribute: CName,
    /// Its length.
    length: usize,
    /// Why netlink-packet-core's parser refused it.
    #[source]
    source: DecodeError,
}

impl TextForm for ReplyErrorKind {
    const WHAT: &'static str = "reply error kind";
}

impl HasKind for ReplyError {
    type Kind = ReplyErrorKind;

    fn kind(&self) -> ReplyErrorKind {
        self.into()
    }
}

#[cfg(test)]
mod tests;
