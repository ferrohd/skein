// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The generic netlink codec (ADR-093, ADR-168): a family's requests and their replies
//! ([`Message`]), sent as a dump ([`dump`]) or acknowledged ([`acknowledged`]), and a reply's
//! attributes read where it enters (`Reader`). The families are their modules': nl80211's wiphys
//! ([`nl80211`](crate::nl80211)), batman-adv ([`batman`](crate::batman)), the simulator's hwsim.

use std::fmt;
use std::marker::PhantomData;

use futures::StreamExt as _;
use genetlink::GenetlinkHandle;
use netlink_packet_core::{
    DecodeError, DefaultNla, DoneMessage, EmitWriter, Emitable, EncodeError, ErrorMessage,
    NLM_F_ACK, NLM_F_DUMP, NLM_F_REQUEST, NetlinkMessage, NetlinkPayload, Parseable,
    ParseableParametrized,
};
use netlink_packet_generic::{GenlFamily, GenlHeader, GenlMessage};

pub(crate) use self::reply::Reader;
pub use self::reply::{ReplyError, ReplyErrorKind};
use crate::{NetlinkError, errno};

mod reply;

/// A generic netlink family requests go to: this crate's (nl80211, batman-adv), or a user's own (the
/// simulator's hwsim).
pub trait Family: fmt::Debug {
    /// Its name, which the kernel resolves to an ID.
    const NAME: &'static str;
    /// The version its requests carry.
    const VERSION: u8;
}

/// A request to a family, or its reply. Its attributes are netlink-packet-core's: a request's
/// built with [`u32_attr`], [`text_attr`] and the like, a reply's kept as they came.
#[derive(Debug)]
pub struct Message<F> {
    command: u8,
    attributes: Vec<DefaultNla>,
    family: PhantomData<F>,
}

impl<F> Message<F> {
    /// A request of `command` to the family, with `attributes` in their order.
    pub const fn new(command: u8, attributes: Vec<DefaultNla>) -> Self {
        Self {
            command,
            attributes,
            family: PhantomData,
        }
    }

    /// Its command.
    pub(crate) const fn command(&self) -> u8 {
        self.command
    }

    /// Its attributes, in order.
    pub(crate) fn attributes(&self) -> &[DefaultNla] {
        &self.attributes
    }
}

/// A dump of a family: its request, and the one reader of its replies, so a dump's replies are read
/// as its own and no other's ([`dump`], [`Replies`]). Sealed: the crate's dumps are all there are,
/// and their reader is the seal's, so only [`Replies::read`] reads replies, the ones [`dump`]
/// received, never a hand-built slice, not even in a caller generic over the dump:
///
/// ```compile_fail,E0624
/// use skein_netlink::genl::{Dump, Message};
///
/// fn read<D: Dump>(replies: &[Message<D::Family>]) {
///     let _ = D::read(replies);
/// }
/// ```
#[expect(
    private_bounds,
    reason = "the seal is crate-private so that its reader is, even through a generic bound"
)]
pub trait Dump: sealed::Sealed {
    /// The family it asks.
    type Family: Family;
    /// What its replies say.
    type Read;
    /// Why they say nothing: a reply that is not what the request asked for.
    type Error;

    /// The request.
    fn request(&self) -> Message<Self::Family>;
}

/// The seal of [`Dump`]: only this crate's dumps implement it, and only it reads their replies.
pub(crate) mod sealed {
    use super::{Dump, Message};

    /// What only this crate's dumps are: the reader of their replies.
    pub(crate) trait Sealed {
        /// What `replies`, every reply of the dump in order, say.
        ///
        /// # Errors
        /// The dump's error for a reply that is not what the request asked for.
        fn read(
            replies: &[Message<<Self as Dump>::Family>],
        ) -> Result<<Self as Dump>::Read, <Self as Dump>::Error>
        where
            Self: Dump;
    }
}

/// Every reply of a dump `D`, which only `D` reads ([`Self::read`]).
#[must_use = "a dump's replies say nothing until they are read"]
pub struct Replies<D: Dump> {
    messages: Vec<Message<D::Family>>,
    dump: PhantomData<fn() -> D>,
}

impl<D: Dump> Replies<D> {
    /// What the replies say, as `D` reads them.
    ///
    /// # Errors
    /// `D`'s error for a reply that is not what the request asked for.
    pub fn read(&self) -> Result<D::Read, D::Error> {
        D::read(&self.messages)
    }
}

impl<D: Dump> fmt::Debug for Replies<D> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Replies")
            .field("messages", &self.messages)
            .finish()
    }
}

/// Sends `dump`'s request over `handle` and collects every reply, for `dump` to read. A refusal is
/// the kernel's errno ([`NetlinkError::Refused`]), whether it refused the dump or ended it with an
/// error.
///
/// # Errors
/// [`NetlinkError::Refused`] if the kernel refused the dump or ended it with an error, and
/// [`NetlinkError::Exchange`] if the request could not be sent or a reply received.
pub async fn dump<D: Dump>(handle: &GenetlinkHandle, dump: &D) -> Result<Replies<D>, NetlinkError> {
    let mut message = NetlinkMessage::from(GenlMessage::from_payload(dump.request()));
    message.header.flags = NLM_F_REQUEST | NLM_F_DUMP;
    let mut replies = handle
        .request(message)
        .await
        .map_err(NetlinkError::genetlink)?;
    let mut messages = Vec::new();
    while let Some(reply) = replies.next().await {
        let payload = reply.map_err(NetlinkError::genetlink)?.payload;
        messages.extend(dumped(payload)?);
    }
    Ok(Replies {
        messages,
        dump: PhantomData,
    })
}

/// What one message of a dump's answer is: a reply, the kernel's refusal (its errno), or nothing.
/// netlink-proto ends the answer at the dump's end, and hands on an end only if it carries an
/// error, so a dump the kernel cut short does not pass for a whole one. Anything else, an
/// acknowledgement or a payload netlink-packet-core adds as the protocol grows, is no reply.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "netlink-packet-core's payload grows with the protocol: any other is no reply"
)]
fn dumped<F>(
    payload: NetlinkPayload<GenlMessage<Message<F>>>,
) -> Result<Option<Message<F>>, NetlinkError> {
    match payload {
        NetlinkPayload::InnerMessage(genl) => Ok(Some(genl.payload)),
        NetlinkPayload::Error(error) if !error.is_ack() => Err(NetlinkError::nack(&error)),
        NetlinkPayload::Done(DoneMessage {
            code: Some(code), ..
        }) if code != 0 => Err(NetlinkError::Refused(errno(code))),
        _ => Ok(None),
    }
}

/// The attribute `kind` holding a 32-bit number, in host order, as `nla_put_u32` puts it.
pub fn u32_attr(kind: u16, value: u32) -> DefaultNla {
    DefaultNla::new(kind, value.to_ne_bytes().to_vec())
}

/// The attribute `kind` holding `text` and its terminating NUL, as `nla_put_string` puts it.
pub fn text_attr(kind: u16, text: &str) -> DefaultNla {
    DefaultNla::new(kind, [text.as_bytes(), &[0]].concat())
}

/// The flag `kind`, set: present, without a value (`nla_put_flag`).
pub fn flag(kind: u16) -> DefaultNla {
    DefaultNla::new(kind, Vec::new())
}

impl<F: Family> GenlFamily for Message<F> {
    fn family_name() -> &'static str {
        F::NAME
    }

    fn command(&self) -> u8 {
        self.command
    }

    fn outbound_version() -> u8 {
        F::VERSION
    }
}

impl<F> Emitable for Message<F> {
    fn emit_value(&self, out: &mut EmitWriter<'_>) -> Result<(), EncodeError> {
        self.attributes.as_slice().emit_nested(out)
    }
}

impl<F> ParseableParametrized<[u8], GenlHeader> for Message<F> {
    fn parse_with_param(buffer: &[u8], header: GenlHeader) -> Result<Self, DecodeError> {
        Ok(Self::new(header.cmd, attributes_of(buffer)?))
    }
}

/// The attributes `bytes` hold, in order: a reply's, after its generic netlink header, or those
/// nested in an attribute's value.
fn attributes_of(bytes: &[u8]) -> Result<Vec<DefaultNla>, DecodeError> {
    Vec::parse(bytes)
}

/// Sends `request` over `handle` and waits for the kernel's acknowledgement: `acknowledgement`.
///
/// # Errors
/// [`NetlinkError::Refused`] if the kernel refused the request, [`NetlinkError::Exchange`] if it
/// could not be sent or its acknowledgement received, and [`NetlinkError::NoReply`] if the kernel
/// acknowledged nothing.
pub async fn acknowledged<F: Family>(
    handle: &GenetlinkHandle,
    request: Message<F>,
) -> Result<u32, NetlinkError> {
    let mut message = NetlinkMessage::from(GenlMessage::from_payload(request));
    message.header.flags = NLM_F_REQUEST | NLM_F_ACK;
    let mut replies = handle
        .request(message)
        .await
        .map_err(NetlinkError::genetlink)?;
    while let Some(reply) = replies.next().await {
        let reply = reply.map_err(NetlinkError::genetlink)?;
        if let NetlinkPayload::Error(error) = reply.payload {
            return acknowledgement(&error);
        }
    }
    Err(NetlinkError::NoReply)
}

/// What an acknowledgement says: 0, or what a command returns on success (hwsim's `NEW_RADIO`
/// returns the radio's ID); or, for a negative code, the errno of the kernel's refusal.
#[expect(
    clippy::map_err_ignore,
    reason = "a negative code is the errno, which `nack` keeps"
)]
fn acknowledgement(error: &ErrorMessage) -> Result<u32, NetlinkError> {
    u32::try_from(error.code).map_err(|_| NetlinkError::nack(error))
}

#[cfg(any(test, feature = "test-util"))]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
