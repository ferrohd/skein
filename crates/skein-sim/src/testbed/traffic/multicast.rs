// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The multicast flows' groups, markings and packets (ADR-121), and the broadcasts' (ADR-140).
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
//! - **Broadcasts** (ADR-140): an EUD sends to the mesh subnet's broadcast address
//!   ([`MESH_BROADCAST`](skein_common::identity::MESH_BROADCAST)) at the port the kernel chose for
//!   its own socket, so no port is set
//!   aside; every other EUD reads them off a packet socket, taking what goes to the address on any
//!   port ([`Takes::Address`]).
//! - **PTT** (07 §7.1): RTP version 2, payload type 111, a [`OPUS_PAYLOAD`]-byte payload (24 kb/s)
//!   every [`FRAME`], the marker bit on a talkspurt's first frame, timestamps at 48 kHz from the
//!   flow's start, each talker's SSRC, first sequence number and first timestamp drawn by the run
//!   ([`skein_sim_model::scenario::rtp_start`]). RTCP SR and SDES (CNAME and NAME `skein-<N>`, the
//!   name of a node without a callsign, 07 §9) at each talkspurt's start and every
//!   [`FRAMES_PER_REPORT`] frames in it. The datagram header of `packet` starts each RTP payload.
//!   The RTP datagram and the sender report are written as ADR-138 does the network's headers:
//!   `#[repr(C)]` structs of network-order fields that zerocopy casts to bytes, laid out as RFC 3550
//!   when the crate compiles ([`PttDatagram`]: the RTP header, the flow's header, then the rest of
//!   the Opus payload, so a payload shorter than the flow's header does not compile); the source
//!   description, as long as its names, byte by byte.
//!
//! [`SA_GROUP`]: skein_common::radio::groups::SA_GROUP
//! [`CHAT_GROUP`]: skein_common::radio::groups::CHAT_GROUP

use std::mem::{offset_of, size_of};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::ops::Range;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::radio::groups::{TALKGROUP_BASE_PORT, TALKGROUP_NETWORK};
use skein_sim_model::scenario::Talkgroup;
use zerocopy::byteorder::network_endian::{U16, U32};
use zerocopy::{Immutable, IntoBytes, KnownLayout, Unaligned};

use super::packet::{HEADER, Header, RawHeader};
use crate::testbed::wire;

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
/// The Opus payload's bytes after the flow's header, which starts it ([`PttDatagram`]): a payload
/// shorter than the header fails to compile here (E0080, with the assertion's message).
#[expect(
    clippy::as_conversions,
    reason = "u16 to usize widens; From is not callable in a const"
)]
const OPUS_AFTER_HEADER: usize = {
    assert!(
        OPUS_PAYLOAD as usize >= HEADER,
        "a PTT frame's Opus payload holds the flow's header"
    );
    OPUS_PAYLOAD as usize - HEADER
};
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
const SR_LENGTH: u16 = 6;
/// A source description's header and its chunk's SSRC, in 32-bit words (RFC 3550 §6.5).
const SDES_HEADER_WORDS: u16 = 2;
/// An SDES item's type and length octets, before its text (RFC 3550 §6.5).
const SDES_ITEM_HEADER: u16 = 2;
/// The octets of a 32-bit word.
const WORD: u16 = 4;
/// The CS6 class's code point (07 §7.1: `qos-dscp=48`).
const CS6: u8 = 48;
/// The DSCP's place in the TOS byte (RFC 2474 §3).
const DSCP_SHIFT: u8 = 2;

/// RTP's fixed header (RFC 3550 §5.1).
#[derive(Debug, Clone, Copy, IntoBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
struct RtpHeader {
    /// V, P, X and CC.
    version_cc: u8,
    /// M and PT.
    marker_type: u8,
    sequence: U16,
    timestamp: U32,
    ssrc: U32,
}

/// An RTCP source description's header and its one chunk's SSRC (RFC 3550 §6.5), before the
/// chunk's items.
#[derive(Debug, Clone, Copy, IntoBytes, Immutable)]
#[repr(C)]
struct SdesHeader {
    /// V, P and SC.
    version_sc: u8,
    packet_type: u8,
    length: U16,
    ssrc: U32,
}

/// An RTCP sender report without report blocks: its header and sender info (RFC 3550 §6.4.1).
#[derive(Debug, Clone, Copy, IntoBytes, Immutable)]
#[repr(C)]
struct SenderReport {
    /// V, P and RC.
    version_rc: u8,
    packet_type: u8,
    length: U16,
    ssrc: U32,
    ntp_seconds: U32,
    ntp_fraction: U32,
    rtp_timestamp: U32,
    packets: U32,
    octets: U32,
}

/// A PTT datagram (07 §7.1): its RTP header, then a frame's Opus payload, which the flow's header
/// starts (`packet`) and zeros fill.
#[derive(Debug, Clone, Copy, IntoBytes, Immutable, KnownLayout, Unaligned)]
#[repr(C)]
pub(super) struct PttDatagram {
    rtp: RtpHeader,
    header: RawHeader,
    opus: [u8; OPUS_AFTER_HEADER],
}

// Each struct is laid out as RFC 3550's: the RTP header's size and offsets are §5.1's, and the
// sender report's length is its own words less one; a PTT datagram is the RTP header and the
// payload.
#[expect(
    clippy::as_conversions,
    reason = "u16 to usize widens; From is not callable in a const"
)]
const _: () = {
    assert!(size_of::<RtpHeader>() == RTP_HEADER);
    assert!(offset_of!(RtpHeader, sequence) == 2);
    assert!(offset_of!(RtpHeader, timestamp) == 4);
    assert!(offset_of!(RtpHeader, ssrc) == 8);
    let words = (SR_LENGTH as usize).saturating_add(1);
    assert!(size_of::<SenderReport>() == words.saturating_mul(size_of::<u32>()));
    assert!(
        size_of::<SdesHeader>() == (SDES_HEADER_WORDS as usize).saturating_mul(size_of::<u32>())
    );
    assert!(size_of::<PttDatagram>() == RTP_DATAGRAM as usize);
    assert!(offset_of!(PttDatagram, header) == RTP_HEADER);
};

/// The RTP and RTCP groups and ports of `talkgroup` (04 §9).
pub(super) fn talkgroup(talkgroup: Talkgroup) -> (SocketAddrV4, SocketAddrV4) {
    let number = talkgroup.get();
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

/// The UDP datagrams a packet socket's reader takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Takes {
    /// Those to a group's address and port (ADR-121).
    Group(SocketAddrV4),
    /// Those to an address, on any port: the mesh subnet's broadcast address, which each sender
    /// sends to at its own port (ADR-140).
    Address(Ipv4Addr),
}

impl Takes {
    /// Whether it takes a datagram to `destination`.
    fn takes(self, destination: SocketAddrV4) -> bool {
        match self {
            Self::Group(group) => destination == group,
            Self::Address(address) => *destination.ip() == address,
        }
    }
}

/// Where the payload of the UDP datagram that `takes` takes is in `packet`, an IPv4 packet whose
/// source is not `own`, and its source. `None` for anything else: another protocol or
/// destination, a fragment, a packet shorter than its headers say, or the reader's own
/// ([`wire::udp_datagram`]).
pub(super) fn udp_to(
    packet: &[u8],
    takes: Takes,
    own: Ipv4Addr,
) -> Option<(Ipv4Addr, Range<usize>)> {
    let datagram = wire::udp_datagram(packet)?;
    (takes.takes(datagram.destination) && datagram.source != own)
        .then_some((datagram.source, datagram.payload))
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
    /// As RFC 3550 lays it out.
    const fn raw(self) -> RtpHeader {
        let marker = match self.talkspurt {
            Talkspurt::Starts => MARKER,
            Talkspurt::Goes => 0,
        };
        RtpHeader {
            version_cc: RTP_VERSION,
            marker_type: marker | OPUS_PAYLOAD_TYPE,
            sequence: U16::new(self.sequence),
            timestamp: U32::new(self.timestamp),
            ssrc: U32::new(self.ssrc),
        }
    }
}

impl PttDatagram {
    /// The datagram of a frame: `rtp`, then the flow's `header` and zeros.
    pub(super) fn new(rtp: Rtp, header: Header) -> Self {
        Self {
            rtp: rtp.raw(),
            header: header.raw(),
            opus: [0; OPUS_AFTER_HEADER],
        }
    }
}

/// The RTP timestamp `since` after the flow's start, from the talker's first one, `first`:
/// continuous at 48 kHz through talkspurts and the silences between them, and wrapping, as RTP's
/// does (RFC 3550 §5.1).
pub(super) const fn rtp_timestamp(first: u32, since: Duration) -> u32 {
    let ticks = since.as_nanos().saturating_mul(TICKS_PER_MS) / NANOS_PER_MS;
    #[expect(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        reason = "RTP's timestamp wraps at 2^32 (RFC 3550 §5.1): its low 32 bits"
    )]
    let wrapped = ticks as u32;
    first.wrapping_add(wrapped)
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
        #[expect(
            clippy::expect_used,
            reason = "skein-N, with N at most 254, is at most 9 bytes"
        )]
        let length = u8::try_from(name.len()).expect("a node's name fits an item");
        #[expect(
            clippy::as_conversions,
            clippy::cast_possible_truncation,
            reason = "NTP's 32-bit seconds wrap (RFC 5905 §6): their low 32 bits"
        )]
        let seconds = self.at.as_secs() as u32;
        // The fraction of a second in 2^-32 s.
        #[expect(
            clippy::as_conversions,
            clippy::cast_possible_truncation,
            reason = "below 2^32, as a subsecond's nanoseconds are below 10^9"
        )]
        let fraction = ((u64::from(self.at.subsec_nanos()) << 32) / 1_000_000_000) as u32;
        let report = SenderReport {
            version_rc: RTP_VERSION,
            packet_type: RTCP_SR,
            length: U16::new(SR_LENGTH),
            ssrc: U32::new(self.ssrc),
            ntp_seconds: U32::new(seconds),
            ntp_fraction: U32::new(fraction),
            rtp_timestamp: U32::new(self.timestamp),
            packets: U32::new(self.packets),
            octets: U32::new(self.octets),
        };
        // The chunk's items, CNAME and NAME, each a type, a length and the name, and their end,
        // padded to 32 bits; the SDES's length is its words less one (§6.5).
        let items = SDES_ITEM_HEADER
            .saturating_add(u16::from(length))
            .saturating_mul(2)
            .saturating_add(1);
        let words = SDES_HEADER_WORDS.saturating_add(items.div_ceil(WORD));
        let sdes = SdesHeader {
            // One chunk: the count of 1 in the first byte's low bits.
            version_sc: RTP_VERSION | 1,
            packet_type: RTCP_SDES,
            length: U16::new(words.saturating_sub(1)),
            ssrc: U32::new(self.ssrc),
        };
        let mut out = report.as_bytes().to_vec();
        let end = out
            .len()
            .saturating_add(usize::from(words.saturating_mul(WORD)));
        out.extend(sdes.as_bytes());
        for item in [SDES_CNAME, SDES_NAME] {
            out.extend([item, length]);
            out.extend(name);
        }
        out.push(SDES_END);
        out.resize(end, 0);
        out
    }
}

#[cfg(test)]
mod tests;
