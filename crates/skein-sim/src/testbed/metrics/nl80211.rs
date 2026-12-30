// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A node's mesh interfaces and their stations from nl80211's replies, checked once, here. Numbers
//! are those of the kernel's `include/uapi/linux/nl80211.h` (asserted against linux-skein's by
//! `checks.header-numbers`, and checked against the kernel's replies recorded in the tests).
//!
//! - **Interfaces:** `wl-nl80211`'s messages. An interface counts if its name is a band's, as Skein
//!   names its mesh interfaces (07, ADR-085); any other is left out. wl-nl80211's attributes grow
//!   with the kernel's: each is taken with `if let`.
//! - **Stations:** read here, from the dump's own messages. wl-nl80211 (0.9, and its successor
//!   netlink-packet-nl80211 to 1.0.0-rc5) reads `NL80211_STA_INFO_AIRTIME_LINK_METRIC` as a u16,
//!   which the kernel puts as a u32 (`nl80211_send_station`), so it refuses every mesh station;
//!   1.0.0-rc6 reads a u32 (ADR-168), and the stations move to it with #460.

// Production code reads the kernel's replies with checked access; a test's out-of-range index is
// its failure report.
#![cfg_attr(not(test), warn(clippy::indexing_slicing))]

use std::time::Duration;

use skein_common::regulatory::{Band, Khz};
use tracing::warn;
use wl_nl80211::{Nl80211Attr, Nl80211ChannelWidth, Nl80211Message};

use super::{Channel, Interface, Plink, Signal, Station, Width};
use crate::testbed::genl::{Message, Nl80211, Reader, ReplyError, u32_attr};
use crate::testbed::rate::{Bitrate, Throughput};

/// The mesh interfaces of an interface dump's `replies`, in their order.
pub(super) fn interfaces<'m>(
    replies: impl IntoIterator<Item = &'m Nl80211Message>,
) -> Vec<Interface> {
    replies.into_iter().filter_map(interface).collect()
}

/// The interface of `reply`, if its name is a band's and it has an index, on its channel if it has
/// one.
///
/// nl80211 gives the channel's frequency and its centre in MHz (`NL80211_ATTR_WIPHY_FREQ`,
/// `NL80211_ATTR_CENTER_FREQ1`), and cfg80211 computes each in kHz in a u32
/// (`ieee80211_channel_to_khz`, `ieee80211_chandef_to_khz`, `include/net/cfg80211.h`): one that
/// no [`Khz`] holds, above 4 294 967 MHz, would overflow the kernel's own arithmetic. Such a centre
/// is left out as a width this code does not know is, its column empty (ADR-111 item 6). Such a
/// frequency leaves out the interface, and with it its stations, and is logged: without it, the
/// interface's row would say it is on no channel.
fn interface(reply: &Nl80211Message) -> Option<Interface> {
    let mut band = None;
    let mut index = None;
    let mut frequency = None;
    let mut width = None;
    let mut center1 = None;
    for attribute in &reply.attributes {
        if let Nl80211Attr::IfName(name) = attribute {
            band = name.parse::<Band>().ok();
        } else if let Nl80211Attr::IfIndex(i) = attribute {
            index = Some(*i);
        } else if let Nl80211Attr::WiphyFreq(mhz) = attribute {
            frequency = Some(*mhz);
        } else if let Nl80211Attr::ChannelWidth(w) = attribute {
            width = self::width(*w);
        } else if let Nl80211Attr::CenterFreq1(mhz) = attribute {
            center1 = Khz::checked_from_mhz(*mhz);
        }
    }
    let (band, index) = (band?, index?);
    let channel = match frequency {
        Some(mhz) => {
            let Some(frequency) = Khz::checked_from_mhz(mhz) else {
                warn!(
                    interface = %band,
                    index,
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

/// `NL80211_CMD_GET_STATION`.
const NL80211_CMD_GET_STATION: u8 = 17;
/// `NL80211_CMD_NEW_STATION`: a station dump's entries.
const NL80211_CMD_NEW_STATION: u8 = 19;
/// `NL80211_ATTR_IFINDEX` (u32).
const NL80211_ATTR_IFINDEX: u16 = 3;
/// `NL80211_ATTR_MAC` (6 bytes): the station's address.
const NL80211_ATTR_MAC: u16 = 6;
/// `NL80211_ATTR_STA_INFO` (nested, `enum nl80211_sta_info`).
const NL80211_ATTR_STA_INFO: u16 = 21;
/// `NL80211_STA_INFO_INACTIVE_TIME` (u32, ms).
const NL80211_STA_INFO_INACTIVE_TIME: u16 = 1;
/// `NL80211_STA_INFO_PLINK_STATE` (u8, `enum nl80211_plink_state`).
const NL80211_STA_INFO_PLINK_STATE: u16 = 6;
/// `NL80211_STA_INFO_SIGNAL` (s8, dBm).
const NL80211_STA_INFO_SIGNAL: u16 = 7;
/// `NL80211_STA_INFO_TX_BITRATE` (nested, `enum nl80211_rate_info`).
const NL80211_STA_INFO_TX_BITRATE: u16 = 8;
/// `NL80211_STA_INFO_RX_PACKETS` (u32).
const NL80211_STA_INFO_RX_PACKETS: u16 = 9;
/// `NL80211_STA_INFO_TX_PACKETS` (u32).
const NL80211_STA_INFO_TX_PACKETS: u16 = 10;
/// `NL80211_STA_INFO_TX_RETRIES` (u32).
const NL80211_STA_INFO_TX_RETRIES: u16 = 11;
/// `NL80211_STA_INFO_TX_FAILED` (u32).
const NL80211_STA_INFO_TX_FAILED: u16 = 12;
/// `NL80211_STA_INFO_SIGNAL_AVG` (s8, dBm).
const NL80211_STA_INFO_SIGNAL_AVG: u16 = 13;
/// `NL80211_STA_INFO_RX_BITRATE` (nested, `enum nl80211_rate_info`).
const NL80211_STA_INFO_RX_BITRATE: u16 = 14;
/// `NL80211_STA_INFO_EXPECTED_THROUGHPUT` (u32, kbit/s).
const NL80211_STA_INFO_EXPECTED_THROUGHPUT: u16 = 27;
/// `NL80211_RATE_INFO_BITRATE32` (u32, multiples of 100 kbit/s).
const NL80211_RATE_INFO_BITRATE32: u16 = 5;
/// `NL80211_PLINK_LISTEN`.
const NL80211_PLINK_LISTEN: u8 = 0;
/// `NL80211_PLINK_OPN_SNT`.
const NL80211_PLINK_OPN_SNT: u8 = 1;
/// `NL80211_PLINK_OPN_RCVD`.
const NL80211_PLINK_OPN_RCVD: u8 = 2;
/// `NL80211_PLINK_CNF_RCVD`.
const NL80211_PLINK_CNF_RCVD: u8 = 3;
/// `NL80211_PLINK_ESTAB`.
const NL80211_PLINK_ESTAB: u8 = 4;
/// `NL80211_PLINK_HOLDING`.
const NL80211_PLINK_HOLDING: u8 = 5;
/// `NL80211_PLINK_BLOCKED`.
const NL80211_PLINK_BLOCKED: u8 = 6;

/// `NL80211_CMD_GET_STATION` of the interface at `interface` (a dump).
pub(super) fn station_dump(interface: u32) -> Message<Nl80211> {
    Message::new(
        NL80211_CMD_GET_STATION,
        vec![u32_attr(NL80211_ATTR_IFINDEX, interface)],
    )
}

/// The stations of a station dump's `replies`, in their order.
pub(super) fn stations(replies: &[Message<Nl80211>]) -> Result<Vec<Station>, ReplyError> {
    replies.iter().map(station).collect()
}

/// The station of `reply`: its address and what the kernel reports of it. The kernel puts each
/// counter and measure only once it has one (`sinfo->filled`), so each may be missing.
fn station(reply: &Message<Nl80211>) -> Result<Station, ReplyError> {
    let entry = Reader::of(reply, NL80211_CMD_NEW_STATION)?;
    let info = entry.required(NL80211_ATTR_STA_INFO, Reader::nested)?;
    let plink = info
        .u8(NL80211_STA_INFO_PLINK_STATE)?
        .map(|state| plink(state).ok_or(info.unknown(NL80211_STA_INFO_PLINK_STATE)))
        .transpose()?;
    Ok(Station {
        address: entry.required(NL80211_ATTR_MAC, Reader::address)?,
        plink,
        signal: info.i8(NL80211_STA_INFO_SIGNAL)?.map(Signal::from_dbm),
        signal_avg: info.i8(NL80211_STA_INFO_SIGNAL_AVG)?.map(Signal::from_dbm),
        expected_throughput: info
            .u32(NL80211_STA_INFO_EXPECTED_THROUGHPUT)?
            .map(Throughput::from_kbps),
        tx_bitrate: bitrate(&info, NL80211_STA_INFO_TX_BITRATE)?,
        rx_bitrate: bitrate(&info, NL80211_STA_INFO_RX_BITRATE)?,
        inactive: info
            .u32(NL80211_STA_INFO_INACTIVE_TIME)?
            .map(|ms| Duration::from_millis(u64::from(ms))),
        tx_packets: info.u32(NL80211_STA_INFO_TX_PACKETS)?,
        tx_retries: info.u32(NL80211_STA_INFO_TX_RETRIES)?,
        tx_failed: info.u32(NL80211_STA_INFO_TX_FAILED)?,
        rx_packets: info.u32(NL80211_STA_INFO_RX_PACKETS)?,
    })
}

/// A peer link's state (`enum nl80211_plink_state`); `None` for one past the enum.
const fn plink(state: u8) -> Option<Plink> {
    match state {
        NL80211_PLINK_LISTEN => Some(Plink::Listen),
        NL80211_PLINK_OPN_SNT => Some(Plink::OpenSent),
        NL80211_PLINK_OPN_RCVD => Some(Plink::OpenReceived),
        NL80211_PLINK_CNF_RCVD => Some(Plink::ConfirmReceived),
        NL80211_PLINK_ESTAB => Some(Plink::Established),
        NL80211_PLINK_HOLDING => Some(Plink::Holding),
        NL80211_PLINK_BLOCKED => Some(Plink::Blocked),
        _ => None,
    }
}

/// The rate in the nested attribute `kind`. The kernel puts the 32-bit rate whenever it knows the
/// rate, the 16-bit one only with it (`nl80211_put_sta_rate`).
fn bitrate(info: &Reader<'_>, kind: u16) -> Result<Option<Bitrate>, ReplyError> {
    match info.nested(kind)? {
        Some(rate) => Ok(rate
            .u32(NL80211_RATE_INFO_BITRATE32)?
            .map(Bitrate::from_100kbps)),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests;
