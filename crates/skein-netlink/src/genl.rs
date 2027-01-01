// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The generic netlink codec (ADR-093, ADR-168): a family's requests and their replies
//! ([`Message`]), sent as a dump ([`dump`]) or acknowledged ([`acknowledged`]), and a reply's
//! attributes read where it enters (`Reader`). The families are their modules': nl80211's wiphys
//! ([`nl80211`](crate::nl80211)), batman-adv ([`batman`](crate::batman)), the simulator's hwsim.

use std::any;
use std::fmt;
use std::marker::PhantomData;

use futures::StreamExt as _;
use netlink_packet_core::{
    DecodeError, DefaultNla, DoneMessage, EmitWriter, Emitable, EncodeError, ErrorMessage,
    NLM_F_ACK, NLM_F_DUMP, NLM_F_REQUEST, NetlinkMessage, NetlinkPayload, Parseable,
    ParseableParametrized,
};
use netlink_packet_generic::{GenlFamily, GenlHeader, GenlMessage};
use skein_common::identity::MacAddress;

pub(crate) use self::reply::Reader;
pub use self::reply::{MalformedAttribute, ReplyError, ReplyErrorKind};
use crate::{GenericHandle, NetlinkError, errno};

mod reply;

/// A generic netlink family requests go to: this crate's (nl80211, batman-adv), or a user's own (the
/// simulator's hwsim).
pub trait Family: fmt::Debug {
    /// Its name, which the kernel resolves to an ID.
    const NAME: &'static str;
    /// The version its requests carry.
    const VERSION: u8;
}

/// A command or an attribute type of a generic netlink family by its C name, as its header names
/// it (`BATADV_ATTR_THROUGHPUT`), which a reply's error shows ([`ReplyError`]):
/// `checks.header-numbers` asserts that a constant's is its identifier and its doc comment's, the
/// name it checks the number of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CName(&'static str);

impl fmt::Display for CName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// A command of the family `F`, by its number and its C name (`*_CMD_*`) in the family's header: a
/// constant whose doc comment cites the name, so `checks.header-numbers` asserts the number `new`
/// is given, and the name is the constant's identifier. The check refuses one anywhere else in
/// production code, and a rename or an alias of the type. A message of `F` takes only `F`'s
/// commands.
pub struct Command<F> {
    number: u8,
    name: CName,
    family: PhantomData<fn() -> F>,
}

impl<F> Command<F> {
    /// The command numbered `number` and named `name` in `F`'s header.
    #[must_use]
    pub const fn new(number: u8, name: &'static str) -> Self {
        Self {
            number,
            name: CName(name),
            family: PhantomData,
        }
    }

    /// Its number, as a message carries it.
    pub(crate) const fn number(self) -> u8 {
        self.number
    }

    /// Its C name.
    pub(crate) const fn name(self) -> CName {
        self.name
    }
}

impl<F> Clone for Command<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F> Copy for Command<F> {}

impl<F> PartialEq for Command<F> {
    fn eq(&self, other: &Self) -> bool {
        (self.number, self.name) == (other.number, other.name)
    }
}

impl<F> Eq for Command<F> {}

impl<F> fmt::Debug for Command<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Command")
            .field("family", &any::type_name::<F>())
            .field("number", &self.number)
            .field("name", &self.name.0)
            .finish()
    }
}

/// An attribute type of the family `F`, by its number and its C name (`*_ATTR_*`) in the family's
/// header: a constant whose doc comment cites the name, so `checks.header-numbers` asserts the
/// number `new` is given, and the name is the constant's identifier. The check refuses one anywhere
/// else in production code, and a rename or an alias of the type. An attribute of `F` takes only
/// `F`'s types, and a reply of `F` is read by them.
pub struct AttributeType<F> {
    number: u16,
    name: CName,
    family: PhantomData<fn() -> F>,
}

impl<F> AttributeType<F> {
    /// The attribute type numbered `number` and named `name` in `F`'s header.
    #[must_use]
    pub const fn new(number: u16, name: &'static str) -> Self {
        Self {
            number,
            name: CName(name),
            family: PhantomData,
        }
    }

    /// Its number, as an attribute carries it.
    pub(crate) const fn number(self) -> u16 {
        self.number
    }

    /// Its C name.
    pub(crate) const fn name(self) -> CName {
        self.name
    }
}

impl<F> Clone for AttributeType<F> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<F> Copy for AttributeType<F> {}

impl<F> PartialEq for AttributeType<F> {
    fn eq(&self, other: &Self) -> bool {
        (self.number, self.name) == (other.number, other.name)
    }
}

impl<F> Eq for AttributeType<F> {}

impl<F> fmt::Debug for AttributeType<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttributeType")
            .field("family", &any::type_name::<F>())
            .field("number", &self.number)
            .field("name", &self.name.0)
            .finish()
    }
}

/// An attribute of a request to the family `F`: its type, one of `F`'s, and its value, in the form
/// the kernel reads it in.
pub struct Attribute<F> {
    nla: DefaultNla,
    family: PhantomData<fn() -> F>,
}

impl<F> Attribute<F> {
    /// A 32-bit number, in host order, as `nla_put_u32` puts it.
    #[must_use]
    pub fn u32(kind: AttributeType<F>, value: u32) -> Self {
        Self::of(kind, value.to_ne_bytes().to_vec())
    }

    /// `text` and its terminating NUL, as `nla_put_string` puts it.
    #[must_use]
    pub fn text(kind: AttributeType<F>, text: &str) -> Self {
        Self::of(kind, [text.as_bytes(), &[0]].concat())
    }

    /// A flag, set: present, without a value (`nla_put_flag`).
    #[must_use]
    pub fn flag(kind: AttributeType<F>) -> Self {
        Self::of(kind, Vec::new())
    }

    /// A MAC address, its six octets (`nla_put(…, ETH_ALEN, …)`).
    #[must_use]
    pub fn mac(kind: AttributeType<F>, address: MacAddress) -> Self {
        Self::of(kind, address.octets().to_vec())
    }

    /// The attribute `kind` holding `value` as it is.
    pub(crate) fn of(kind: AttributeType<F>, value: Vec<u8>) -> Self {
        Self {
            nla: DefaultNla::new(kind.number(), value),
            family: PhantomData,
        }
    }
}

impl<F> fmt::Debug for Attribute<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Attribute")
            .field("family", &any::type_name::<F>())
            .field("nla", &self.nla)
            .finish()
    }
}

/// A request to a family, or its reply: its command and its attributes, a request's of the family's
/// types ([`Attribute`]), a reply's kept as they came.
#[derive(Debug)]
pub struct Message<F> {
    command: u8,
    attributes: Vec<DefaultNla>,
    family: PhantomData<F>,
}

impl<F> Message<F> {
    /// A request of `command` to the family, with `attributes` in their order. Both are the
    /// family's own: another family's command does not compile,
    ///
    /// ```compile_fail,E0308
    /// # use skein_netlink::batman::Batadv;
    /// # use skein_netlink::genl::{Command, Family, Message};
    /// # #[derive(Debug)]
    /// # struct Other;
    /// # impl Family for Other {
    /// #     const NAME: &'static str = "other";
    /// #     const VERSION: u8 = 1;
    /// # }
    /// let other: Command<Other> = Command::new(8, "OTHER_CMD_GET");
    /// let request = Message::<Batadv>::new(other, Vec::new());
    /// ```
    ///
    /// nor another family's attribute:
    ///
    /// ```compile_fail,E0308
    /// # use skein_netlink::batman::Batadv;
    /// # use skein_netlink::genl::{Attribute, AttributeType, Command, Family, Message};
    /// # #[derive(Debug)]
    /// # struct Other;
    /// # impl Family for Other {
    /// #     const NAME: &'static str = "other";
    /// #     const VERSION: u8 = 1;
    /// # }
    /// let ifindex = AttributeType::new(3, "OTHER_ATTR_IFINDEX");
    /// let other: Attribute<Other> = Attribute::u32(ifindex, 7);
    /// let originators = Command::new(8, "BATADV_CMD_GET_ORIGINATORS");
    /// let request = Message::<Batadv>::new(originators, vec![other]);
    /// ```
    #[must_use]
    pub fn new(command: Command<F>, attributes: Vec<Attribute<F>>) -> Self {
        Self::from_parts(
            command.number(),
            attributes
                .into_iter()
                .map(|attribute| attribute.nla)
                .collect(),
        )
    }

    /// The message of `command` and `attributes`, numbers as they go out or came in, whatever their
    /// types: a request's, or a reply's as it came.
    pub(crate) const fn from_parts(command: u8, attributes: Vec<DefaultNla>) -> Self {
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

    /// Emits its attributes into `out`, as they go out after its generic netlink header
    /// ([`Payload`]'s `Emitable`, and the tests' `emitted`).
    pub(crate) fn emit_attributes(&self, out: &mut EmitWriter<'_>) -> Result<(), EncodeError> {
        self.attributes.as_slice().emit_nested(out)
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
pub async fn dump<D: Dump>(handle: &GenericHandle, dump: &D) -> Result<Replies<D>, NetlinkError> {
    let mut message = NetlinkMessage::from(GenlMessage::from_payload(Payload(dump.request())));
    message.header.flags = NLM_F_REQUEST | NLM_F_DUMP;
    let mut replies = handle
        .genetlink()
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
pub(crate) fn dumped<F>(
    payload: NetlinkPayload<GenlMessage<Payload<F>>>,
) -> Result<Option<Message<F>>, NetlinkError> {
    match payload {
        NetlinkPayload::InnerMessage(genl) => Ok(Some(genl.payload.0)),
        NetlinkPayload::Error(error) if !error.is_ack() => Err(NetlinkError::nack(&error)),
        NetlinkPayload::Done(DoneMessage {
            code: Some(code), ..
        }) if code != 0 => Err(NetlinkError::Refused(errno(code))),
        _ => Ok(None),
    }
}

/// A message as netlink-packet-generic carries it, as a generic netlink message's payload: the
/// crate's alone, so that netlink-packet-generic's and netlink-packet-core's traits are no part of
/// [`Message`]'s API.
#[derive(Debug)]
pub(crate) struct Payload<F>(pub(crate) Message<F>);

impl<F: Family> GenlFamily for Payload<F> {
    fn family_name() -> &'static str {
        F::NAME
    }

    fn command(&self) -> u8 {
        self.0.command
    }

    fn outbound_version() -> u8 {
        F::VERSION
    }
}

impl<F> Emitable for Payload<F> {
    fn emit_value(&self, out: &mut EmitWriter<'_>) -> Result<(), EncodeError> {
        self.0.emit_attributes(out)
    }
}

impl<F> ParseableParametrized<[u8], GenlHeader> for Payload<F> {
    fn parse_with_param(buffer: &[u8], header: GenlHeader) -> Result<Self, DecodeError> {
        Ok(Self(Message::from_parts(
            header.cmd,
            attributes_of(buffer)?,
        )))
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
    handle: &GenericHandle,
    request: Message<F>,
) -> Result<u32, NetlinkError> {
    let mut message = NetlinkMessage::from(GenlMessage::from_payload(Payload(request)));
    message.header.flags = NLM_F_REQUEST | NLM_F_ACK;
    let mut replies = handle
        .genetlink()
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
