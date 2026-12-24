// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The multicast flows' groups, markings and packets (ADR-121).
//!
//! - **Groups** (04 §9): ATAK's SA [`SA_GROUP`] and `GeoChat` [`CHAT_GROUP`]; talkgroup n's RTP on
//!   `239.73.16.n:40000+2n` and its RTCP on the port after ([`talkgroup`]).
//! - **Sending** ([`Marking`]): from the sender's address, which is also its `IP_MULTICAST_IF`
//!   (the bound address alone already picks its interface; the option says so, as pttd's
//!   `multicast-iface` does), with TTL [`MULTICAST_TTL`] and no loopback. PTT is marked CS6
//!   (07 §7.1); the EUDs' flows are not (ADR-110).
//! - **Receiving** ([`Membership`]): an EUD that sends IGMP joins the group; one that never does
//!   reads the IPv4 packets that reach its namespace off a packet socket ([`udp_to`]), as such a
//!   phone still gets what its link brings (T22); a node joins on `br0`, as pttd will.
//! - **PTT** (07 §7.1): RTP version 2, payload type 111, a [`OPUS_PAYLOAD`]-byte payload (24 kb/s)
//!   every [`FRAME`], the marker bit on a talkspurt's first frame, timestamps at 48 kHz from the
//!   flow's start, each talker's SSRC, first sequence number and first timestamp drawn by the run
//!   ([`skein_sim_model::scenario::rtp_start`]). RTCP SR and SDES (CNAME and NAME `skein-<N>`, the
//!   name of a node without a callsign, 07 §9) at each talkspurt's start and every
//!   [`FRAMES_PER_REPORT`] frames in it. The datagram header of `packet` starts each RTP payload.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::ops::Range;
use std::time::Duration;

use skein_common::identity::NodeId;

/// ATAK's SA group and port (04 §9).
pub(super) const SA_GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 2, 3, 1), 6969);
/// ATAK's `GeoChat` group and port (04 §9).
pub(super) const CHAT_GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 10, 10, 1), 17012);
/// The talkgroups' RTP groups, `239.73.16.n` (04 §9), less the talkgroup's number.
const TALKGROUP_NETWORK: [u8; 3] = [239, 73, 16];
/// The first port of the talkgroups' RTP, talkgroup n's at this plus 2n (04 §9).
const TALKGROUP_BASE_PORT: u16 = 40_000;
/// The multicast TTL: the mesh is one subnet (04 §9), and GStreamer's `udpsink`, which pttd uses
/// (07 §7.1), sends with 1 by default.
pub(crate) const MULTICAST_TTL: u32 = 1;
/// A PTT frame's length (07 §7.1).
pub(super) const FRAME: Duration = Duration::from_millis(20);
/// How many frames lie between two RTCP reports in a talkspurt: 5 s of them (07 §7.1).
pub(super) const FRAMES_PER_REPORT: u32 = 250;
const _: () = assert!(
    FRAME.as_millis() * 250 == 5000,
    "a report every 5 s of frames"
);
/// Opus's RTP clock in ticks per millisecond: 48 kHz (07 §7.1, RFC 7587 §4.1).
const TICKS_PER_MS: u128 = 48;
/// Nanoseconds in a millisecond.
const NANOS_PER_MS: u128 = 1_000_000;
/// Opus's payload type (07 §7.1).
const OPUS_PAYLOAD_TYPE: u8 = 111;
/// A frame's Opus payload at 24 kb/s: 24 000 b/s · 20 ms / 8 (07 §7.1).
pub(super) const OPUS_PAYLOAD: u16 = 60;
/// The fixed RTP header without CSRCs (RFC 3550 §5.1).
const RTP_HEADER_BYTES: u16 = 12;
/// The same, as an index into a datagram.
#[expect(
    clippy::as_conversions,
    reason = "u16 to usize widens; From is not callable in a const"
)]
pub(super) const RTP_HEADER: usize = RTP_HEADER_BYTES as usize;
/// A PTT datagram: its RTP header and payload.
pub(super) const RTP_DATAGRAM: u16 = RTP_HEADER_BYTES + OPUS_PAYLOAD;
/// RTP version 2 in a packet's first two bits, no padding, extension or CSRC (RFC 3550 §5.1).
const RTP_VERSION: u8 = 0x80;
/// The marker bit in the second byte.
const MARKER: u8 = 0x80;
/// RTCP's packet type of a sender report (RFC 3550 §12.1).
const RTCP_SR: u8 = 200;
/// RTCP's packet type of a source description (RFC 3550 §12.1).
const RTCP_SDES: u8 = 202;
/// The SDES item CNAME (RFC 3550 §6.5).
const SDES_CNAME: u8 = 1;
/// The SDES item NAME (RFC 3550 §6.5).
const SDES_NAME: u8 = 2;
/// The end of an SDES chunk's items (RFC 3550 §6.5).
const SDES_END: u8 = 0;
/// A sender report without report blocks, in 32-bit words less one (RFC 3550 §6.4.1).
const SR_LENGTH: u8 = 6;
/// The CS6 class's code point (07 §7.1: `qos-dscp=48`).
const CS6: u8 = 48;
/// The DSCP's place in the TOS byte (RFC 2474 §3).
const DSCP_SHIFT: u8 = 2;
/// IPv4's version (RFC 791).
const IPV4_VERSION: u8 = 4;
/// The shortest IPv4 header, in 32-bit words (RFC 791).
const IPV4_MIN_WORDS: u8 = 5;
/// UDP's protocol number.
const UDP: u8 = 17;
/// The fragment offset's bits and the More Fragments flag, in an IPv4 header's bytes 6 and 7.
const FRAGMENT: u16 = 0x3fff;
/// A UDP header (RFC 768).
const UDP_HEADER: usize = 8;

/// The RTP and RTCP groups and ports of talkgroup `number` (1–16, 04 §9).
pub(super) fn talkgroup(number: u8) -> (SocketAddrV4, SocketAddrV4) {
    let [a, b, c] = TALKGROUP_NETWORK;
    let group = Ipv4Addr::new(a, b, c, number);
    let rtp = TALKGROUP_BASE_PORT.saturating_add(u16::from(number).saturating_mul(2));
    (
        SocketAddrV4::new(group, rtp),
        SocketAddrV4::new(group, rtp.saturating_add(1)),
    )
}

/// How a flow's packets are marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Marking {
    /// Not at all, as an EUD sends (ADR-110).
    Unmarked,
    /// CS6, as pttd sends voice (07 §7.1).
    Cs6,
}

impl Marking {
    /// The TOS byte.
    pub(crate) const fn tos(self) -> u8 {
        match self {
            Self::Unmarked => 0,
            Self::Cs6 => CS6 << DSCP_SHIFT,
        }
    }
}

/// How a receiver gets a group's datagrams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Membership {
    /// It joins the group, and so sends IGMP.
    Joins,
    /// It never joins, and reads what reaches its namespace.
    Listens,
}

/// Where the payload of the UDP datagram to `group` is in `packet`, an IPv4 packet whose source is
/// not `own`, and its source. `None` for anything else: another protocol or destination, a
/// fragment, a packet shorter than its headers say, or the reader's own.
pub(super) fn udp_to(
    packet: &[u8],
    group: SocketAddrV4,
    own: Ipv4Addr,
) -> Option<(Ipv4Addr, Range<usize>)> {
    let field =
        |at: usize| -> Option<[u8; 4]> { packet.get(at..at.checked_add(4)?)?.try_into().ok() };
    let [version_words, _, total_high, total_low] = field(0)?;
    let [_, _, flags_high, flags_low] = field(4)?;
    let [_, protocol, _, _] = field(8)?;
    let source = Ipv4Addr::from(field(12)?);
    let destination = Ipv4Addr::from(field(16)?);
    let words = version_words & 0x0f;
    let header = usize::from(words).checked_mul(4)?;
    let total = usize::from(u16::from_be_bytes([total_high, total_low]));
    if version_words >> 4 != IPV4_VERSION
        || words < IPV4_MIN_WORDS
        || protocol != UDP
        || u16::from_be_bytes([flags_high, flags_low]) & FRAGMENT != 0
        || destination != *group.ip()
        || source == own
    {
        return None;
    }
    let udp = packet.get(header..total)?;
    let &[_, _, port_high, port_low, length_high, length_low, ..] = udp else {
        return None;
    };
    let length = usize::from(u16::from_be_bytes([length_high, length_low]));
    if u16::from_be_bytes([port_high, port_low]) != group.port()
        || length < UDP_HEADER
        || length > udp.len()
    {
        return None;
    }
    Some((
        source,
        header.checked_add(UDP_HEADER)?..header.checked_add(length)?,
    ))
}

/// Where a talkspurt is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Talkspurt {
    /// Its first frame: the marker bit is set.
    Starts,
    /// Any later frame.
    Goes,
}

/// An RTP header of the PTT stand-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Rtp {
    /// Where the talkspurt is.
    pub(super) talkspurt: Talkspurt,
    /// The sequence number.
    pub(super) sequence: u16,
    /// The timestamp.
    pub(super) timestamp: u32,
    /// The talker's SSRC.
    pub(super) ssrc: u32,
}

impl Rtp {
    /// Writes the header at the start of `datagram`, which is at least [`RTP_HEADER`] long.
    pub(super) fn write(self, datagram: &mut [u8]) {
        let marker = match self.talkspurt {
            Talkspurt::Starts => MARKER,
            Talkspurt::Goes => 0,
        };
        let fields = [RTP_VERSION, marker | OPUS_PAYLOAD_TYPE]
            .into_iter()
            .chain(self.sequence.to_be_bytes())
            .chain(self.timestamp.to_be_bytes())
            .chain(self.ssrc.to_be_bytes());
        for (slot, byte) in datagram.iter_mut().zip(fields) {
            *slot = byte;
        }
    }
}

/// The RTP timestamp `since` after the flow's start, from the talker's first one, `first`:
/// continuous at 48 kHz through talkspurts and the silences between them, and wrapping, as RTP's
/// does (RFC 3550 §5.1).
pub(super) const fn rtp_timestamp(first: u32, since: Duration) -> u32 {
    let ticks = since.as_nanos().saturating_mul(TICKS_PER_MS) / NANOS_PER_MS;
    let [.., a, b, c, d] = ticks.to_be_bytes();
    first.wrapping_add(u32::from_be_bytes([a, b, c, d]))
}

/// What a talker's RTCP report says (RFC 3550 §6.4.1): its SSRC and node, its time, the RTP
/// timestamp then, and the RTP packets and payload octets it has sent. Its time is the run's,
/// from t = 0, not the date: the reports' NTP times only need to advance with the RTP timestamps,
/// and every namespace shares the run's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Report {
    /// The talker's SSRC.
    pub(super) ssrc: u32,
    /// The talker's node.
    pub(super) node: NodeId,
    /// When, from the run's t = 0.
    pub(super) at: Duration,
    /// The RTP timestamp then.
    pub(super) timestamp: u32,
    /// The RTP packets sent.
    pub(super) packets: u32,
    /// Their payloads' octets.
    pub(super) octets: u32,
}

impl Report {
    /// The compound RTCP packet (RFC 3550 §6.1): a sender report without report blocks (§6.4.1),
    /// then a source description of one chunk with CNAME and NAME `skein-<N>`, its items ended and
    /// padded to 32 bits (§6.5).
    pub(super) fn packet(self) -> Vec<u8> {
        let name = format!("skein-{}", self.node);
        let name = name.as_bytes();
        // "skein-254" is 9 bytes: an item's length always fits.
        let length = u8::try_from(name.len()).unwrap_or(u8::MAX);
        let seconds = u32::try_from(self.at.as_secs()).unwrap_or(u32::MAX);
        // The fraction of a second in 2^-32 s: below 2^32, as a subsecond's nanoseconds are
        // below 10^9.
        let fraction = (u64::from(self.at.subsec_nanos()) << 32) / 1_000_000_000;
        let fraction = u32::try_from(fraction).unwrap_or(u32::MAX);
        let mut out = Vec::new();
        out.extend([RTP_VERSION, RTCP_SR, 0, SR_LENGTH]);
        for word in [
            self.ssrc,
            seconds,
            fraction,
            self.timestamp,
            self.packets,
            self.octets,
        ] {
            out.extend(word.to_be_bytes());
        }
        let sdes = out.len();
        // One chunk: the count of 1 in the first byte's low bits.
        out.extend([RTP_VERSION | 1, RTCP_SDES, 0, 0]);
        out.extend(self.ssrc.to_be_bytes());
        for item in [SDES_CNAME, SDES_NAME] {
            out.extend([item, length]);
            out.extend(name);
        }
        out.push(SDES_END);
        out.resize(out.len().next_multiple_of(4), 0);
        let words = (out.len().saturating_sub(sdes) / 4).saturating_sub(1);
        let [_, _, high, low] = u32::try_from(words).unwrap_or(0).to_be_bytes();
        if let Some(field) = out.get_mut(sdes.saturating_add(2)..sdes.saturating_add(4)) {
            field.copy_from_slice(&[high, low]);
        }
        out
    }
}

#[cfg(test)]
mod tests;
