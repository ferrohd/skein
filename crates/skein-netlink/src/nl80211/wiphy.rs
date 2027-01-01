// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! nl80211's wiphys: its generic netlink family, a wiphy's move into a namespace, and a channel's
//! `card_max` in its wiphy dump (ADR-105). Numbers are those of the kernel's
//! `include/uapi/linux/nl80211.h`: each is a constant whose doc comment starts with its C name, and
//! `checks.header-numbers` asserts it against linux-skein's headers.

use std::num::ParseIntError;
use std::os::fd::{AsRawFd as _, BorrowedFd};
use std::str::FromStr;

use futures::TryStreamExt as _;
use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::{Khz, TxLevel};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use wl_nl80211::{
    Nl80211Attr, Nl80211BandAttr, Nl80211Frequency, Nl80211FrequencyAttr, Nl80211Message,
};

use crate::genl::{Attribute, AttributeType, Command, Family, Message, acknowledged};
use crate::{GenericHandle, NetlinkError};

/// nl80211's generic netlink family and its version (`nl80211_fam`).
const NL80211_FAMILY: &str = "nl80211";
const NL80211_VERSION: u8 = 1;
/// `NL80211_CMD_SET_WIPHY_NETNS`.
const NL80211_CMD_SET_WIPHY_NETNS: Command<Nl80211> =
    Command::new(49, "NL80211_CMD_SET_WIPHY_NETNS");
/// `NL80211_ATTR_WIPHY` (u32).
const NL80211_ATTR_WIPHY: AttributeType<Nl80211> = AttributeType::new(1, "NL80211_ATTR_WIPHY");
/// `NL80211_ATTR_NETNS_FD` (u32).
const NL80211_ATTR_NETNS_FD: AttributeType<Nl80211> =
    AttributeType::new(219, "NL80211_ATTR_NETNS_FD");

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

/// The wiphy dump of `wiphy` over `handle`: what its card allows on each channel, which only
/// [`WiphyDump::card_max`] reads.
///
/// # Errors
/// [`NetlinkError::Refused`] if the kernel refused the dump, [`NetlinkError::Exchange`] if
/// wl-nl80211 could not send it or decode a reply.
pub async fn wiphy_dump(handle: &GenericHandle, wiphy: Wiphy) -> Result<WiphyDump, NetlinkError> {
    let messages = handle
        .nl80211()
        .wiphy()
        .get()
        .wiphy_index(wiphy.0)
        .execute()
        .await
        .map_ok(|reply| reply.payload)
        .try_collect()
        .await?;
    Ok(WiphyDump(messages))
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
    const WHAT: &'static str = "channel maximum error kind";
}

impl HasKind for NoChannelMax {
    type Kind = NoChannelMaxKind;

    fn kind(&self) -> NoChannelMaxKind {
        self.into()
    }
}

/// What a wiphy dump's `messages` say the channel at `frequency` allows: its
/// `NL80211_FREQUENCY_ATTR_MAX_TX_POWER`, rounded down to whole dBm, since the card allows no
/// more. A split dump spreads a band's channels over several messages, so every message is
/// searched.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "wl-nl80211's attributes grow with the kernel's: a match takes the one wanted"
)]
fn card_max<'m>(
    messages: impl IntoIterator<Item = &'m Nl80211Message>,
    frequency: Khz,
) -> Result<TxLevel, NoChannelMax> {
    messages
        .into_iter()
        .flat_map(|message| &message.attributes)
        .filter_map(|attribute| match attribute {
            Nl80211Attr::WiphyBands(bands) => Some(bands),
            _ => None,
        })
        .flatten()
        .flat_map(|band| &band.attributes)
        .filter_map(|attribute| match attribute {
            Nl80211BandAttr::Freqs(channels) => Some(channels),
            _ => None,
        })
        .flatten()
        .find(|channel| centre(channel) == Some(frequency))
        .ok_or(NoChannelMax::NotListed)
        .and_then(allowed)
}

/// A channel's centre: its MHz (`NL80211_FREQUENCY_ATTR_FREQ`) and its kHz offset (`_OFFSET`);
/// none without its MHz, or past `u32` kHz.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "wl-nl80211's attributes grow with the kernel's: a match takes the ones wanted"
)]
fn centre(channel: &Nl80211Frequency) -> Option<Khz> {
    let mut mhz = None;
    let mut offset = 0;
    for attribute in &channel.attributes {
        match attribute {
            Nl80211FrequencyAttr::Freq(f) => mhz = Some(*f),
            Nl80211FrequencyAttr::Offset(khz) => offset = *khz,
            _ => {}
        }
    }
    mhz.and_then(Khz::checked_from_mhz)
        .and_then(|grid| grid.as_khz().checked_add(offset))
        .map(Khz::from_khz)
}

/// What a channel allows: nothing if it is disabled or has no power, else its power in whole dBm.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "wl-nl80211's attributes grow with the kernel's: a match takes the one wanted"
)]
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
        .find_map(|attribute| match attribute {
            Nl80211FrequencyAttr::MaxTxPower(mbm) => Some(*mbm),
            _ => None,
        })
        .ok_or(NoChannelMax::NoPower)?;
    Ok(TxLevel::from_mbm_floor(mbm))
}

/// `nl80211`.
#[derive(Debug)]
pub(crate) struct Nl80211;

impl Family for Nl80211 {
    const NAME: &'static str = NL80211_FAMILY;
    const VERSION: u8 = NL80211_VERSION;
}

/// Moves `wiphy` into the namespace open as `netns` over `handle`, and waits for the kernel's
/// acknowledgement ([`acknowledged`]): the descriptor stays borrowed until the kernel has taken the
/// request, which carries only its number.
///
/// # Errors
/// As [`acknowledged`]'s.
pub async fn move_wiphy(
    handle: &GenericHandle,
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
            Attribute::u32(NL80211_ATTR_WIPHY, wiphy.0),
            Attribute::u32(NL80211_ATTR_NETNS_FD, fd),
        ],
    )
}

#[cfg(test)]
mod tests;
