// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A node's mesh interfaces and their stations from wl-nl80211's messages, checked once, here
//! (checked against the kernel's replies recorded in the tests). wl-nl80211's attributes grow with
//! the kernel's: each is taken with `if let`.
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
use skein_common::identity::MacAddress;
use skein_common::name::{TextForm, UnknownName};
use skein_common::regulatory::{Band, Khz};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tracing::warn;
use wl_nl80211::{
    Nl80211Attr, Nl80211ChannelWidth, Nl80211Command, Nl80211Handle, Nl80211Message,
    Nl80211PeerLinkState, Nl80211RateInfo, Nl80211StaInfo,
};

use crate::testbed::netlink::{IfIndex, NetlinkError, nl80211_refused};
use crate::testbed::rate::{Bitrate, Throughput};

/// A node's mesh interface, named for its band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Interface {
    band: Band,
    index: IfIndex,
    channel: Option<Channel>,
}

impl Interface {
    /// The interface of `band` at `index`, on `channel` if it has one.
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
    pub(crate) const fn band(&self) -> Band {
        self.band
    }

    /// Its interface index, which its stations are dumped by.
    #[must_use]
    pub(crate) const fn index(&self) -> IfIndex {
        self.index
    }

    /// Its channel, if it is on one.
    #[must_use]
    pub(crate) const fn channel(&self) -> Option<Channel> {
        self.channel
    }
}

/// The channel an interface operates on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Channel {
    /// Its primary channel's centre.
    pub(crate) frequency: Khz,
    /// Its width, if the kernel gives one this code knows.
    pub(crate) width: Option<Width>,
    /// The centre of the whole channel, if the kernel gives it.
    pub(crate) center1: Option<Khz>,
}

/// A channel's width: one of nl80211's (`enum nl80211_chan_width`, in its order). The text form is
/// the `width` column's: the MHz, `20-noht` or `80+80` (ADR-111).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(crate) enum Width {
    /// 20 MHz without HT.
    #[strum(to_string = "20-noht")]
    NoHt20,
    /// 20 MHz.
    #[strum(to_string = "20")]
    Mhz20,
    /// 40 MHz.
    #[strum(to_string = "40")]
    Mhz40,
    /// 80 MHz.
    #[strum(to_string = "80")]
    Mhz80,
    /// 80+80 MHz.
    #[strum(to_string = "80+80")]
    Mhz80Plus80,
    /// 160 MHz.
    #[strum(to_string = "160")]
    Mhz160,
    /// 5 MHz.
    #[strum(to_string = "5")]
    Mhz5,
    /// 10 MHz.
    #[strum(to_string = "10")]
    Mhz10,
    /// 1 MHz (S1G).
    #[strum(to_string = "1")]
    Mhz1,
    /// 2 MHz (S1G).
    #[strum(to_string = "2")]
    Mhz2,
    /// 4 MHz (S1G).
    #[strum(to_string = "4")]
    Mhz4,
    /// 8 MHz (S1G).
    #[strum(to_string = "8")]
    Mhz8,
    /// 16 MHz (S1G).
    #[strum(to_string = "16")]
    Mhz16,
    /// 320 MHz.
    #[strum(to_string = "320")]
    Mhz320,
}

impl TextForm for Width {
    const WHAT: &'static str = "channel width";
}

pub(crate) use skein_sim_model::records::PeerLink as Plink;

/// A signal level in whole dBm, nl80211's (`NL80211_STA_INFO_SIGNAL`,
/// `NL80211_STA_INFO_SIGNAL_AVG`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Signal(i8);

impl Signal {
    /// `dbm` dBm, as nl80211 gives it.
    #[must_use]
    pub(crate) const fn from_dbm(dbm: i8) -> Self {
        Self(dbm)
    }

    /// In dBm.
    #[must_use]
    pub(crate) const fn dbm(self) -> i8 {
        self.0
    }
}

/// A mesh station: a peer heard on an interface, as nl80211 reports it. A field the kernel left out
/// is `None`; the counters are cumulative, as the kernel keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Station {
    /// The peer's address on the band.
    pub(crate) address: MacAddress,
    /// The peer link's state.
    pub(crate) plink: Option<Plink>,
    /// The last frame's signal.
    pub(crate) signal: Option<Signal>,
    /// The average signal.
    pub(crate) signal_avg: Option<Signal>,
    /// Rate control's expected throughput.
    pub(crate) expected_throughput: Option<Throughput>,
    /// The last transmit rate.
    pub(crate) tx_bitrate: Option<Bitrate>,
    /// The last receive rate.
    pub(crate) rx_bitrate: Option<Bitrate>,
    /// How long since the peer was last heard.
    pub(crate) inactive: Option<Duration>,
    /// Frames sent to it.
    pub(crate) tx_packets: Option<u32>,
    /// Retries of those.
    pub(crate) tx_retries: Option<u32>,
    /// Frames to it that failed.
    pub(crate) tx_failed: Option<u32>,
    /// Frames received from it.
    pub(crate) rx_packets: Option<u32>,
}

/// The mesh interfaces of the namespace `handle`'s socket is in: nl80211's interface dump, read
/// here ([`interfaces`]).
///
/// # Errors
/// [`NetlinkError::Refused`] if the kernel refused the dump, [`NetlinkError::Nl80211`] if
/// wl-nl80211 could not send it or decode a reply.
pub(crate) async fn interface_dump(handle: &Nl80211Handle) -> Result<Vec<Interface>, NetlinkError> {
    let replies: Vec<_> = handle
        .interface()
        .get(Vec::new())
        .execute()
        .await
        .try_collect()
        .await
        .map_err(nl80211_refused)?;
    Ok(interfaces(replies.iter().map(|reply| &reply.payload)))
}

/// The station dump of `interface` over `handle`, which only [`StationDump::read`] reads.
///
/// # Errors
/// [`NetlinkError::Refused`] if the kernel refused the dump
/// ([`GONE`](crate::testbed::netlink::GONE) if the interface is no longer there),
/// [`NetlinkError::Nl80211`] if wl-nl80211 could not send it or decode a reply.
pub(crate) async fn station_dump(
    handle: &Nl80211Handle,
    interface: Interface,
) -> Result<StationDump, NetlinkError> {
    let replies: Vec<_> = handle
        .station()
        .dump(interface.index().get())
        .execute()
        .await
        .try_collect()
        .await
        .map_err(nl80211_refused)?;
    Ok(StationDump(
        replies.into_iter().map(|reply| reply.payload).collect(),
    ))
}

/// Every entry of an interface's station dump ([`station_dump`]).
#[derive(Debug)]
#[must_use = "a dump's entries say nothing until they are read"]
pub(crate) struct StationDump(Vec<Nl80211Message>);

impl StationDump {
    /// The stations of the dump, in their order ([`stations`]).
    ///
    /// # Errors
    /// [`StationError`] for the first entry that is not a station, lacks its address or its
    /// information, or holds a peer link state past the kernel's enum.
    pub(crate) fn read(&self) -> Result<Vec<Station>, StationError> {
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
            index = IfIndex::new(*i);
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

/// The station of `reply`: its address and what the kernel reports of it. The kernel puts each
/// counter and measure only once it has one (`sinfo->filled`), so each may be missing.
fn station(reply: &Nl80211Message) -> Result<Station, StationError> {
    if reply.cmd != Nl80211Command::NewStation {
        return Err(StationError::Command(u8::from(reply.cmd)));
    }
    let mut address = None;
    let mut info = None;
    for attribute in &reply.attributes {
        if let Nl80211Attr::Mac(octets) = attribute {
            address = Some(MacAddress::new(*octets));
        } else if let Nl80211Attr::StaInfo(attributes) = attribute {
            info = Some(attributes);
        }
    }
    let mut station = Station {
        address: address.ok_or(StationError::NoAddress)?,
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
    for attribute in info.ok_or(StationError::NoInfo)? {
        if let Nl80211StaInfo::PeerLinkState(state) = attribute {
            station.plink = Some(plink(*state).ok_or(StationError::Plink(u8::from(*state)))?);
        } else if let Nl80211StaInfo::Signal(dbm) = attribute {
            station.signal = Some(Signal::from_dbm(*dbm));
        } else if let Nl80211StaInfo::SignalAvg(dbm) = attribute {
            station.signal_avg = Some(Signal::from_dbm(*dbm));
        } else if let Nl80211StaInfo::ExpectedThroughput(kbps) = attribute {
            station.expected_throughput = Some(Throughput::from_kbps(*kbps));
        } else if let Nl80211StaInfo::TxBitrate(rate) = attribute {
            station.tx_bitrate = bitrate(rate);
        } else if let Nl80211StaInfo::RxBitrate(rate) = attribute {
            station.rx_bitrate = bitrate(rate);
        } else if let Nl80211StaInfo::InactiveTime(ms) = attribute {
            station.inactive = Some(Duration::from_millis(u64::from(*ms)));
        } else if let Nl80211StaInfo::TxPackets(count) = attribute {
            station.tx_packets = Some(*count);
        } else if let Nl80211StaInfo::TxRetries(count) = attribute {
            station.tx_retries = Some(*count);
        } else if let Nl80211StaInfo::TxFailed(count) = attribute {
            station.tx_failed = Some(*count);
        } else if let Nl80211StaInfo::RxPackets(count) = attribute {
            station.rx_packets = Some(*count);
        }
    }
    Ok(station)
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
fn bitrate(rate: &[Nl80211RateInfo]) -> Option<Bitrate> {
    rate.iter().find_map(|attribute| {
        if let Nl80211RateInfo::Bitrate32(rate) = attribute {
            Some(Bitrate::from_100kbps(*rate))
        } else {
            None
        }
    })
}

/// Why a station dump's entry is not what was asked. An entry wl-nl80211 cannot decode fails the
/// dump before it gets here, with wl-nl80211's error.
#[derive(Debug, Error)]
pub(crate) enum StationError {
    /// An entry of another command than `NL80211_CMD_NEW_STATION`.
    #[error("an entry of command {0}, not a station")]
    Command(u8),
    /// An entry without its station's address (`NL80211_ATTR_MAC`).
    #[error("a station without its address")]
    NoAddress,
    /// An entry without its station's information (`NL80211_ATTR_STA_INFO`).
    #[error("a station without its information")]
    NoInfo,
    /// A peer link state past the kernel's enum.
    #[error("a station whose peer link state is {0}, which this code does not know")]
    Plink(u8),
}

#[cfg(test)]
mod tests;
