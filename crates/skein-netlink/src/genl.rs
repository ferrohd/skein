// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The generic netlink codec (ADR-093, ADR-168): a family's requests and their replies
//! ([`Message`]), sent as a dump ([`dump`]) or acknowledged ([`acknowledged`]), a reply's attributes
//! read where it enters (`Reader`); and nl80211's family, its move of a wiphy into a namespace,
//! and a channel's `card_max` in its wiphy dump (ADR-105). Numbers are those of the kernel's
//! `include/uapi/linux/nl80211.h`: each is a constant whose doc comment starts with its C name, and
//! `checks.header-numbers` asserts it against linux-skein's headers.

use std::fmt;
use std::marker::PhantomData;
use std::num::ParseIntError;
use std::os::fd::{AsRawFd as _, BorrowedFd};
use std::str::FromStr;

use futures::{StreamExt as _, TryStreamExt as _};
use genetlink::GenetlinkHandle;
use netlink_packet_core::{
    DecodeError, DefaultNla, EmitWriter, Emitable, EncodeError, ErrorMessage, NLM_F_ACK,
    NLM_F_DUMP, NLM_F_REQUEST, NetlinkMessage, NetlinkPayload, Parseable, ParseableParametrized,
};
use netlink_packet_generic::{GenlFamily, GenlHeader, GenlMessage};
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::{Khz, TxLevel};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use wl_nl80211::{
    Nl80211Attr, Nl80211BandAttr, Nl80211Frequency, Nl80211FrequencyAttr, Nl80211Handle,
    Nl80211Message,
};

pub(crate) use self::reply::Reader;
pub use self::reply::{ReplyError, ReplyErrorKind};
use crate::{NetlinkError, errno};

mod reply;

/// nl80211's generic netlink family and its version (`nl80211_fam`).
const NL80211_FAMILY: &str = "nl80211";
const NL80211_VERSION: u8 = 1;
/// `NL80211_CMD_SET_WIPHY_NETNS`.
const NL80211_CMD_SET_WIPHY_NETNS: u8 = 49;
/// `NL80211_ATTR_WIPHY` (u32).
const NL80211_ATTR_WIPHY: u16 = 1;
/// `NL80211_ATTR_NETNS_FD` (u32).
const NL80211_ATTR_NETNS_FD: u16 = 219;

/// A radio's wiphy index, which nl80211 names it by: read from its decimal text, as sysfs gives it
/// (`FromStr`), and used only by the requests here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wiphy(u32);

impl FromStr for Wiphy {
    type Err = ParseIntError;

    fn from_str(text: &str) -> Result<Self, ParseIntError> {
        text.parse().map(Self)
    }
}

/// mBm in a dBm (`NL80211_FREQUENCY_ATTR_MAX_TX_POWER` is in mBm).
const MBM_PER_DBM: u32 = 100;

/// The wiphy dump of `wiphy` over `handle`: what its card allows on each channel, which only
/// [`WiphyDump::card_max`] reads.
///
/// # Errors
/// [`NetlinkError::Refused`] if the kernel refused the dump, [`NetlinkError::Nl80211`] if
/// wl-nl80211 could not send it or decode a reply.
pub async fn wiphy_dump(handle: &Nl80211Handle, wiphy: Wiphy) -> Result<WiphyDump, NetlinkError> {
    let replies: Vec<_> = handle
        .wiphy()
        .get()
        .wiphy_index(wiphy.0)
        .execute()
        .await
        .try_collect()
        .await?;
    Ok(WiphyDump(
        replies.into_iter().map(|reply| reply.payload).collect(),
    ))
}

/// Every message of a wiphy dump ([`wiphy_dump`]).
#[derive(Debug)]
#[must_use = "a dump's messages say nothing until they are read"]
pub struct WiphyDump(Vec<Nl80211Message>);

impl WiphyDump {
    /// What the card allows on the channel at `frequency`: 05 §2.3's `card_max` (`card_max`).
    ///
    /// # Errors
    /// [`NoChannelMax`] with why the dump gives none.
    pub fn card_max(&self, frequency: Khz) -> Result<TxLevel, NoChannelMax> {
        card_max(&self.0, frequency)
    }
}

/// Why a wiphy dump gives no `card_max` for a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(NoChannelMaxKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`NoChannelMax`]: its label in logs and metrics (ADR-216), which its \
           message, the error's `Display`, is not."
)]
pub enum NoChannelMax {
    /// No message lists the channel.
    #[error("the card lists no such channel")]
    #[strum_discriminants(strum(to_string = "channel-not-listed"))]
    NotListed,
    /// The channel is disabled (`NL80211_FREQUENCY_ATTR_DISABLED`).
    #[error("the channel is disabled")]
    #[strum_discriminants(strum(to_string = "channel-disabled"))]
    Disabled,
    /// The channel is listed without a power (`NL80211_FREQUENCY_ATTR_MAX_TX_POWER`).
    #[error("the channel has no maximum TX power")]
    #[strum_discriminants(strum(to_string = "channel-no-power"))]
    NoPower,
}

impl TextForm for NoChannelMaxKind {
    const WHAT: &'static str = "channel maximum error";
}

impl NoChannelMax {
    /// Its kind, its label in logs and metrics.
    #[must_use]
    pub const fn kind(self) -> NoChannelMaxKind {
        match self {
            Self::NotListed => NoChannelMaxKind::NotListed,
            Self::Disabled => NoChannelMaxKind::Disabled,
            Self::NoPower => NoChannelMaxKind::NoPower,
        }
    }
}

/// What a wiphy dump's `messages` say the channel at `frequency` allows: its
/// `NL80211_FREQUENCY_ATTR_MAX_TX_POWER`, rounded down to whole dBm, since the card allows no
/// more. A split dump spreads a band's channels over several messages, so every message is
/// searched.
fn card_max<'m>(
    messages: impl IntoIterator<Item = &'m Nl80211Message>,
    frequency: Khz,
) -> Result<TxLevel, NoChannelMax> {
    // wl-nl80211's enums grow with the kernel's attributes: `if let` takes the one wanted.
    messages
        .into_iter()
        .flat_map(|message| &message.attributes)
        .filter_map(|attribute| {
            if let Nl80211Attr::WiphyBands(bands) = attribute {
                Some(bands)
            } else {
                None
            }
        })
        .flatten()
        .flat_map(|band| &band.attributes)
        .filter_map(|attribute| {
            if let Nl80211BandAttr::Freqs(channels) = attribute {
                Some(channels)
            } else {
                None
            }
        })
        .flatten()
        .find(|channel| centre(channel) == Some(frequency))
        .ok_or(NoChannelMax::NotListed)
        .and_then(allowed)
}

/// A channel's centre: its MHz (`NL80211_FREQUENCY_ATTR_FREQ`) and its kHz offset (`_OFFSET`);
/// none without its MHz, or past `u32` kHz.
fn centre(channel: &Nl80211Frequency) -> Option<Khz> {
    let mut mhz = None;
    let mut offset = 0;
    for attribute in &channel.attributes {
        if let Nl80211FrequencyAttr::Freq(f) = attribute {
            mhz = Some(*f);
        } else if let Nl80211FrequencyAttr::Offset(khz) = attribute {
            offset = *khz;
        }
    }
    mhz.and_then(Khz::checked_from_mhz)
        .and_then(|grid| grid.as_khz().checked_add(offset))
        .map(Khz::from_khz)
}

/// What a channel allows: nothing if it is disabled or has no power, else its power in whole dBm.
fn allowed(channel: &Nl80211Frequency) -> Result<TxLevel, NoChannelMax> {
    let disabled = channel
        .attributes
        .iter()
        .any(|attribute| matches!(attribute, Nl80211FrequencyAttr::Disabled));
    if disabled {
        return Err(NoChannelMax::Disabled);
    }
    let mbm = channel
        .attributes
        .iter()
        .find_map(|attribute| {
            if let Nl80211FrequencyAttr::MaxTxPower(mbm) = attribute {
                Some(*mbm)
            } else {
                None
            }
        })
        .ok_or(NoChannelMax::NoPower)?;
    Ok(TxLevel::from_dbm(
        u8::try_from(mbm / MBM_PER_DBM).unwrap_or(u8::MAX),
    ))
}

/// A generic netlink family requests go to: this crate's (nl80211, batman-adv), or a user's own (the
/// simulator's hwsim).
pub trait Family: fmt::Debug {
    /// Its name, which the kernel resolves to an ID.
    const NAME: &'static str;
    /// The version its requests carry.
    const VERSION: u8;
}

/// `nl80211`.
#[derive(Debug)]
pub(crate) struct Nl80211;

impl Family for Nl80211 {
    const NAME: &'static str = NL80211_FAMILY;
    const VERSION: u8 = NL80211_VERSION;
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
/// [`NetlinkError::Genetlink`] if the request could not be sent or a reply received.
pub async fn dump<D: Dump>(handle: &GenetlinkHandle, dump: &D) -> Result<Replies<D>, NetlinkError> {
    let mut message = NetlinkMessage::from(GenlMessage::from_payload(dump.request()));
    message.header.flags = NLM_F_REQUEST | NLM_F_DUMP;
    let mut replies = handle
        .request(message)
        .await
        .map_err(NetlinkError::Genetlink)?;
    let mut messages = Vec::new();
    while let Some(reply) = replies.next().await {
        let payload = reply.map_err(NetlinkError::Genetlink)?.payload;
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
fn dumped<F>(
    payload: NetlinkPayload<GenlMessage<Message<F>>>,
) -> Result<Option<Message<F>>, NetlinkError> {
    if let NetlinkPayload::InnerMessage(genl) = payload {
        Ok(Some(genl.payload))
    } else if let NetlinkPayload::Error(error) = &payload
        && !error.is_ack()
    {
        Err(NetlinkError::nack(error))
    } else if let NetlinkPayload::Done(done) = &payload
        && let Some(code) = done.code
        && code != 0
    {
        Err(NetlinkError::Refused(errno(code)))
    } else {
        Ok(None)
    }
}

/// Moves `wiphy` into the namespace open as `netns` over `handle`, and waits for the kernel's
/// acknowledgement ([`acknowledged`]): the descriptor stays borrowed until the kernel has taken the
/// request, which carries only its number.
///
/// # Errors
/// As [`acknowledged`]'s.
pub async fn move_wiphy(
    handle: GenetlinkHandle,
    wiphy: Wiphy,
    netns: BorrowedFd<'_>,
) -> Result<(), NetlinkError> {
    acknowledged(handle, set_wiphy_netns(wiphy, netns))
        .await
        .map(drop)
}

/// `NL80211_CMD_SET_WIPHY_NETNS`: moves `wiphy` into the namespace open as `netns`, which only
/// [`move_wiphy`] sends, holding the descriptor until the kernel has taken it.
fn set_wiphy_netns(wiphy: Wiphy, netns: BorrowedFd<'_>) -> Message<Nl80211> {
    // An open descriptor is never negative.
    let fd = netns.as_raw_fd().cast_unsigned();
    Message::new(
        NL80211_CMD_SET_WIPHY_NETNS,
        vec![
            u32_attr(NL80211_ATTR_WIPHY, wiphy.0),
            u32_attr(NL80211_ATTR_NETNS_FD, fd),
        ],
    )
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
/// [`NetlinkError::Refused`] if the kernel refused the request, [`NetlinkError::Genetlink`] if it
/// could not be sent or its acknowledgement received, and [`NetlinkError::NoReply`] if the kernel
/// acknowledged nothing.
pub async fn acknowledged<F: Family>(
    handle: GenetlinkHandle,
    request: Message<F>,
) -> Result<u32, NetlinkError> {
    let mut message = NetlinkMessage::from(GenlMessage::from_payload(request));
    message.header.flags = NLM_F_REQUEST | NLM_F_ACK;
    let mut replies = handle
        .request(message)
        .await
        .map_err(NetlinkError::Genetlink)?;
    while let Some(reply) = replies.next().await {
        let reply = reply.map_err(NetlinkError::Genetlink)?;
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
