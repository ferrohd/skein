// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A node's mesh interfaces and their stations from wl-nl80211's messages, checked once, here
//! (checked against the kernel's replies recorded in the tests); and the wiphys ([`Wiphy`],
//! [`wiphy_dump`], [`move_wiphy`]). wl-nl80211's attributes grow with the kernel's and its enums
//! are `#[non_exhaustive]`: a `match` takes the ones wanted, and its `_` arm leaves the others.
//!
//! - **Interfaces:** an interface counts if its name is a band's, as Skein names its mesh
//!   interfaces (07, ADR-085); any other is left out.
//! - **Stations:** each entry of the station dump, `NL80211_CMD_NEW_STATION`, with its address and
//!   its station information. netlink-packet-nl80211 reads every mesh station since 1.0.0-rc6, which
//!   reads `NL80211_STA_INFO_AIRTIME_LINK_METRIC` as the u32 the kernel puts (ADR-168, ADR-111
//!   item 2).

// Production code reads the kernel's replies with checked access; a test's out-of-range index is
// its failure report.
#![cfg_attr(not(test), warn(clippy::indexing_slicing))]

use std::time::Duration;

use futures::TryStreamExt as _;
use skein_common::error::HasKind;
use skein_common::identity::MacAddress;
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::{
    Band, Bitrate, IfIndex, Khz, PeerLink as Plink, Signal, Throughput, Width,
};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tracing::warn;
use wl_nl80211::{
    Nl80211Attr, Nl80211ChannelWidth, Nl80211Command, Nl80211Message, Nl80211PeerLinkState,
    Nl80211RateInfo, Nl80211StaInfo,
};

use crate::{GenericHandle, NetlinkError};

pub(crate) mod wiphy;

pub use self::wiphy::{NoChannelMax, NoChannelMaxKind, Wiphy, WiphyDump, move_wiphy, wiphy_dump};

/// A node's mesh interface, named for its band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interface {
    band: Band,
    index: IfIndex,
    channel: Option<Channel>,
}

impl Interface {
    /// The interface of `band` at `index`, on `channel` if it has one: as a dump reads it, so no
    /// user makes up an interface (other crates' tests take one from `testing::interface`).
    #[must_use]
    pub(crate) const fn new(band: Band, index: IfIndex, channel: Option<Channel>) -> Self {
        Self {
            band,
            index,
            channel,
        }
    }

    /// Its band.
    #[must_use]
    pub const fn band(&self) -> Band {
        self.band
    }

    /// Its interface index, which its stations are dumped by.
    #[must_use]
    pub const fn index(&self) -> IfIndex {
        self.index
    }

    /// Its channel, if it is on one.
    #[must_use]
    pub const fn channel(&self) -> Option<Channel> {
        self.channel
    }
}

/// The channel an interface operates on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    /// Its primary channel's centre.
    pub frequency: Khz,
    /// Its width, if the kernel gives one this code knows.
    pub width: Option<Width>,
    /// The centre of the whole channel, if the kernel gives it.
    pub center1: Option<Khz>,
}

/// A mesh station: a peer heard on an interface, as nl80211 reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Station {
    /// The peer's address on the band.
    pub address: MacAddress,
    /// What the kernel reports of it.
    pub info: StationInfo,
}

/// What the kernel reports of a station. The kernel puts each counter and measure only once it has
/// one (`sinfo->filled`), so each may be `None`, and a station it has measured nothing of yet has
/// them all `None` ([`Self::UNMEASURED`]). The counters are cumulative, as the kernel keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StationInfo {
    /// The peer link's state.
    pub plink: Option<Plink>,
    /// The last frame's signal.
    pub signal: Option<Signal>,
    /// The average signal.
    pub signal_avg: Option<Signal>,
    /// Rate control's expected throughput.
    pub expected_throughput: Option<Throughput>,
    /// The last transmit rate.
    pub tx_bitrate: Option<Bitrate>,
    /// The last receive rate.
    pub rx_bitrate: Option<Bitrate>,
    /// How long since the peer was last heard.
    pub inactive: Option<Duration>,
    /// Frames sent to it.
    pub tx_packets: Option<u32>,
    /// Retries of those.
    pub tx_retries: Option<u32>,
    /// Frames to it that failed.
    pub tx_failed: Option<u32>,
    /// Frames received from it.
    pub rx_packets: Option<u32>,
}

impl StationInfo {
    /// A station the kernel has measured nothing of yet: `sinfo->filled` empty, every field `None`.
    pub const UNMEASURED: Self = Self {
        plink: None,
        signal: None,
        signal_avg: None,
        expected_throughput: None,
        tx_bitrate: None,
        rx_bitrate: None,
        inactive: None,
        tx_packets: None,
        tx_retries: None,
        tx_failed: None,
        rx_packets: None,
    };
}

/// The mesh interfaces of the namespace `handle`'s socket is in: nl80211's interface dump, read
/// here (`interfaces`).
///
/// # Errors
/// [`NetlinkError::Refused`] if the kernel refused the dump, [`NetlinkError::Exchange`] if
/// wl-nl80211 could not send it or decode a reply.
pub async fn interface_dump(handle: &GenericHandle) -> Result<Vec<Interface>, NetlinkError> {
    let messages: Vec<Nl80211Message> = handle
        .nl80211()
        .interface()
        .get(Vec::new())
        .execute()
        .await
        .map_ok(|reply| reply.payload)
        .try_collect()
        .await?;
    Ok(interfaces(&messages))
}

/// The station dump of `interface` over `handle`, which only [`StationDump::read`] reads.
///
/// # Errors
/// [`NetlinkError::Refused`] if the kernel refused the dump
/// ([`GONE`](crate::GONE) if the interface is no longer there),
/// [`NetlinkError::Exchange`] if wl-nl80211 could not send it or decode a reply.
pub async fn station_dump(
    handle: &GenericHandle,
    interface: Interface,
) -> Result<StationDump, NetlinkError> {
    let messages = handle
        .nl80211()
        .station()
        .dump(interface.index().into())
        .execute()
        .await
        .map_ok(|reply| reply.payload)
        .try_collect()
        .await?;
    Ok(StationDump(messages))
}

/// Every entry of an interface's station dump ([`station_dump`]).
#[derive(Debug)]
#[must_use = "a dump's entries say nothing until they are read"]
pub struct StationDump(Vec<Nl80211Message>);

impl StationDump {
    /// The stations of the dump, in their order (`stations`).
    ///
    /// # Errors
    /// [`StationError`] for the first entry that is not a station, lacks its address or its
    /// information, or holds a peer link state past the kernel's enum.
    pub fn read(&self) -> Result<Vec<Station>, StationError> {
        stations(&self.0)
    }
}

/// The mesh interfaces of an interface dump's `replies`, in their order.
fn interfaces<'m>(replies: impl IntoIterator<Item = &'m Nl80211Message>) -> Vec<Interface> {
    replies.into_iter().filter_map(interface).collect()
}

/// The interface of `reply`, if its name is a band's and it has an index, which is never 0, on its
/// channel if it has one.
///
/// nl80211 gives the channel's frequency and its centre in MHz (`NL80211_ATTR_WIPHY_FREQ`,
/// `NL80211_ATTR_CENTER_FREQ1`), and cfg80211 computes each in kHz in a u32
/// (`ieee80211_channel_to_khz`, `ieee80211_chandef_to_khz`, `include/net/cfg80211.h`): one that
/// no [`Khz`] holds, above 4 294 967 MHz, would overflow the kernel's own arithmetic. Such a centre
/// is left out as a width this code does not know is, its column empty (ADR-111 item 6). Such a
/// frequency leaves out the interface, and with it its stations, and is logged: without it, the
/// interface's row would say it is on no channel.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "wl-nl80211's attributes grow with the kernel's: a match takes the ones wanted"
)]
fn interface(reply: &Nl80211Message) -> Option<Interface> {
    let mut band = None;
    let mut index = None;
    let mut frequency = None;
    let mut width = None;
    let mut center1 = None;
    for attribute in &reply.attributes {
        match attribute {
            Nl80211Attr::IfName(name) => band = name.parse::<Band>().ok(),
            Nl80211Attr::IfIndex(i) => index = IfIndex::try_from(*i).ok(),
            Nl80211Attr::WiphyFreq(mhz) => frequency = Some(*mhz),
            Nl80211Attr::ChannelWidth(w) => width = self::width(*w),
            Nl80211Attr::CenterFreq1(mhz) => center1 = Khz::checked_from_mhz(*mhz),
            _ => {}
        }
    }
    let (band, index) = (band?, index?);
    let channel = match frequency {
        Some(mhz) => {
            let Some(frequency) = Khz::checked_from_mhz(mhz) else {
                warn!(
                    interface = %band,
                    index = index.get(),
                    mhz,
                    "an interface on a frequency beyond u32 kHz is left out"
                );
                return None;
            };
            Some(Channel {
                frequency,
                width,
                center1,
            })
        }
        None => None,
    };
    Some(Interface::new(band, index, channel))
}

/// nl80211's width; `None` for one this code does not know, such as one a later kernel adds. That
/// one goes the way of an attribute this code does not know: it is left out, so its column is
/// empty, as a column the kernel left out is (ADR-111 item 6), and the interface keeps its row and
/// its stations.
const fn width(width: Nl80211ChannelWidth) -> Option<Width> {
    match width {
        Nl80211ChannelWidth::NoHt20 => Some(Width::NoHt20),
        Nl80211ChannelWidth::Mhz80Plus80 => Some(Width::Mhz80Plus80),
        // wl-nl80211 names each of the others by its MHz.
        Nl80211ChannelWidth::Mhz(mhz) => match mhz {
            20 => Some(Width::Mhz20),
            40 => Some(Width::Mhz40),
            80 => Some(Width::Mhz80),
            160 => Some(Width::Mhz160),
            5 => Some(Width::Mhz5),
            10 => Some(Width::Mhz10),
            1 => Some(Width::Mhz1),
            2 => Some(Width::Mhz2),
            4 => Some(Width::Mhz4),
            8 => Some(Width::Mhz8),
            16 => Some(Width::Mhz16),
            320 => Some(Width::Mhz320),
            _ => None,
        },
        // A variant a later wl-nl80211 adds, as its enum is `#[non_exhaustive]`, is a width this
        // code does not know either.
        Nl80211ChannelWidth::Other(_) | _ => None,
    }
}

/// The stations of a station dump's `replies`, in their order.
///
/// # Errors
/// [`StationError`] for the first entry that is not a station, lacks its address or its
/// information, or holds a peer link state past the kernel's enum.
fn stations<'m>(
    replies: impl IntoIterator<Item = &'m Nl80211Message>,
) -> Result<Vec<Station>, StationError> {
    replies.into_iter().map(station).collect()
}

/// The station of `reply`: its address and what the kernel reports of it.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "wl-nl80211's attributes grow with the kernel's: a match takes the ones wanted"
)]
fn station(reply: &Nl80211Message) -> Result<Station, StationError> {
    if reply.cmd != Nl80211Command::NewStation {
        return Err(StationError::Command(u8::from(reply.cmd)));
    }
    let mut address = None;
    let mut info = None;
    for attribute in &reply.attributes {
        match attribute {
            Nl80211Attr::Mac(octets) => address = Some(MacAddress::new(*octets)),
            Nl80211Attr::StaInfo(attributes) => info = Some(attributes),
            _ => {}
        }
    }
    Ok(Station {
        address: address.ok_or(StationError::NoAddress)?,
        info: station_info(info.ok_or(StationError::NoInfo)?)?,
    })
}

/// What a station's information, `NL80211_ATTR_STA_INFO`'s `attributes`, reports of it: each
/// counter and measure the kernel put, the others `None`.
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "wl-nl80211's attributes grow with the kernel's: a match takes the ones wanted"
)]
fn station_info(attributes: &[Nl80211StaInfo]) -> Result<StationInfo, StationError> {
    let mut info = StationInfo::UNMEASURED;
    for attribute in attributes {
        match attribute {
            Nl80211StaInfo::PeerLinkState(state) => {
                info.plink = Some(plink(*state).ok_or(StationError::Plink(u8::from(*state)))?);
            }
            Nl80211StaInfo::Signal(dbm) => info.signal = Some(Signal::from_dbm(*dbm)),
            Nl80211StaInfo::SignalAvg(dbm) => info.signal_avg = Some(Signal::from_dbm(*dbm)),
            Nl80211StaInfo::ExpectedThroughput(kbps) => {
                info.expected_throughput = Some(Throughput::from_kbps(*kbps));
            }
            Nl80211StaInfo::TxBitrate(rate) => info.tx_bitrate = bitrate(rate),
            Nl80211StaInfo::RxBitrate(rate) => info.rx_bitrate = bitrate(rate),
            Nl80211StaInfo::InactiveTime(ms) => {
                info.inactive = Some(Duration::from_millis(u64::from(*ms)));
            }
            Nl80211StaInfo::TxPackets(count) => info.tx_packets = Some(*count),
            Nl80211StaInfo::TxRetries(count) => info.tx_retries = Some(*count),
            Nl80211StaInfo::TxFailed(count) => info.tx_failed = Some(*count),
            Nl80211StaInfo::RxPackets(count) => info.rx_packets = Some(*count),
            _ => {}
        }
    }
    Ok(info)
}

/// A peer link's state; `None` for one past the kernel's `enum nl80211_plink_state`.
const fn plink(state: Nl80211PeerLinkState) -> Option<Plink> {
    match state {
        Nl80211PeerLinkState::Listen => Some(Plink::Listen),
        Nl80211PeerLinkState::OpenSent => Some(Plink::OpenSent),
        Nl80211PeerLinkState::OpenReceived => Some(Plink::OpenReceived),
        Nl80211PeerLinkState::ConfirmReceived => Some(Plink::ConfirmReceived),
        Nl80211PeerLinkState::Established => Some(Plink::Established),
        Nl80211PeerLinkState::Holding => Some(Plink::Holding),
        Nl80211PeerLinkState::Blocked => Some(Plink::Blocked),
        // So is a variant a later wl-nl80211 adds, as its enum is `#[non_exhaustive]`.
        Nl80211PeerLinkState::Other(_) | _ => None,
    }
}

/// The rate of a rate's attributes. The kernel puts the 32-bit rate whenever it knows the rate, the
/// 16-bit one only with it (`nl80211_put_sta_rate`).
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "wl-nl80211's attributes grow with the kernel's: a match takes the one wanted"
)]
fn bitrate(rate: &[Nl80211RateInfo]) -> Option<Bitrate> {
    rate.iter().find_map(|attribute| match attribute {
        Nl80211RateInfo::Bitrate32(rate) => Some(Bitrate::from_100kbps(*rate)),
        _ => None,
    })
}

/// Why a station dump's entry is not what was asked. An entry wl-nl80211 cannot decode fails the
/// dump before it gets here, with wl-nl80211's error.
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(StationErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`StationError`], without its number: its label in logs and metrics \
           (ADR-216)."
)]
pub enum StationError {
    /// An entry of another command than `NL80211_CMD_NEW_STATION`.
    #[error("an entry of command {0}, not a station")]
    #[strum_discriminants(strum(to_string = "station-command"))]
    Command(u8),
    /// An entry without its station's address (`NL80211_ATTR_MAC`).
    #[error("a station without its address")]
    #[strum_discriminants(strum(to_string = "station-no-address"))]
    NoAddress,
    /// An entry without its station's information (`NL80211_ATTR_STA_INFO`).
    #[error("a station without its information")]
    #[strum_discriminants(strum(to_string = "station-no-info"))]
    NoInfo,
    /// A peer link state past the kernel's enum.
    #[error("a station whose peer link state is {0}, which this code does not know")]
    #[strum_discriminants(strum(to_string = "station-plink-unknown"))]
    Plink(u8),
}

impl TextForm for StationErrorKind {
    const WHAT: &'static str = "station error kind";
}

impl HasKind for StationError {
    type Kind = StationErrorKind;

    fn kind(&self) -> StationErrorKind {
        self.into()
    }
}

#[cfg(test)]
mod tests;
