// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the multicast flows' groups, markings and packets.

use rstest::rstest;
use skein_common::identity::MESH_BROADCAST;
use skein_common::radio::groups::SA_GROUP;
use skein_common::testing::{ms, node_id};

use skein_sim_model::ids::FlowIndex;
use skein_sim_model::testing;

use super::*;

/// `port` of `group`.
fn at(group: [u8; 4], port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::from(group), port)
}

#[rstest]
#[case::the_first(1, at([239, 73, 16, 1], 40002), at([239, 73, 16, 1], 40003))]
#[case::talkgroup_7(7, at([239, 73, 16, 7], 40014), at([239, 73, 16, 7], 40015))]
#[case::the_last(16, at([239, 73, 16, 16], 40032), at([239, 73, 16, 16], 40033))]
fn talkgroup_n_sends_rtp_to_port_40000_plus_2n_and_rtcp_to_the_next(
    #[case] number: u8,
    #[case] rtp: SocketAddrV4,
    #[case] rtcp: SocketAddrV4,
) {
    assert_eq!(talkgroup(testing::talkgroup(number)), (rtp, rtcp));
}

#[test]
fn ptt_is_marked_cs6_and_the_euds_flows_are_not() {
    assert_eq!(
        Marking::Cs6.tos(),
        0xc0,
        "DSCP 48 in the TOS byte's top six bits"
    );
    assert_eq!(Marking::Unmarked.tos(), 0);
}

/// What a test IPv4 packet is: its header's first byte, its flags and fragment offset, its
/// protocol, source and destination, its UDP destination port, and what follows the UDP header.
struct Packet {
    version_words: u8,
    fragment: u16,
    protocol: u8,
    source: [u8; 4],
    destination: [u8; 4],
    port: u16,
    payload: Vec<u8>,
}

impl Packet {
    /// A datagram from 10.73.1.100 to SA with `payload`.
    fn sa(payload: &[u8]) -> Self {
        Self {
            version_words: 0x45,
            fragment: 0x4000,
            protocol: wire::IPPROTO_UDP,
            source: [10, 73, 1, 100],
            destination: [239, 2, 3, 1],
            port: 6969,
            payload: payload.to_vec(),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let header = usize::from(self.version_words & 0x0f) * 4;
        let udp_length = u16::try_from(self.payload.len())
            .ok()
            .and_then(|length| length.checked_add(8))
            .expect("short");
        let total = u16::try_from(header)
            .ok()
            .and_then(|header| header.checked_add(udp_length))
            .expect("short");
        let mut out = vec![self.version_words, 0];
        out.extend(total.to_be_bytes());
        out.extend([0, 0]);
        out.extend(self.fragment.to_be_bytes());
        out.extend([1, self.protocol, 0, 0]);
        out.extend(self.source);
        out.extend(self.destination);
        out.resize(header, 0);
        out.extend(40_000_u16.to_be_bytes());
        out.extend(self.port.to_be_bytes());
        out.extend(udp_length.to_be_bytes());
        out.extend([0, 0]);
        out.extend(&self.payload);
        out
    }
}

/// The reader's own address, node 7's EUD's.
const OWN: Ipv4Addr = Ipv4Addr::new(10, 73, 7, 100);
/// The source of [`Packet::sa`].
const FROM_1: Option<Ipv4Addr> = Some(Ipv4Addr::new(10, 73, 1, 100));

#[rstest]
#[case::the_groups(Packet::sa(b"SKT1"), FROM_1)]
#[case::with_ip_options(
    Packet {
        version_words: 0x46,
        ..Packet::sa(b"SKT1")
    },
    FROM_1
)]
#[case::another_group(
    Packet {
        destination: [224, 10, 10, 1],
        ..Packet::sa(b"SKT1")
    },
    None
)]
#[case::another_port(
    Packet {
        port: 17012,
        ..Packet::sa(b"SKT1")
    },
    None
)]
#[case::its_own(
    Packet {
        source: OWN.octets(),
        ..Packet::sa(b"SKT1")
    },
    None
)]
#[case::tcp(
    Packet {
        protocol: 6,
        ..Packet::sa(b"SKT1")
    },
    None
)]
#[case::ipv6(
    Packet {
        version_words: 0x65,
        ..Packet::sa(b"SKT1")
    },
    None
)]
#[case::a_header_too_short(
    Packet {
        version_words: 0x44,
        ..Packet::sa(b"SKT1")
    },
    None
)]
#[case::a_first_fragment(
    Packet {
        fragment: 0x2000,
        ..Packet::sa(b"SKT1")
    },
    None
)]
#[case::a_later_fragment(
    Packet {
        fragment: 0x0001,
        ..Packet::sa(b"SKT1")
    },
    None
)]
fn a_packet_socket_reader_takes_only_the_groups_datagrams_from_others(
    #[case] packet: Packet,
    #[case] expected: Option<Ipv4Addr>,
) {
    let bytes = packet.bytes();
    let found = udp_to(&bytes, Takes::Group(SA_GROUP), OWN);
    assert_eq!(found.as_ref().map(|(source, _)| *source), expected);
    if let Some((_, payload)) = found {
        assert_eq!(&bytes[payload], b"SKT1");
    }
}

/// The same to the mesh subnet's broadcast address, at `port`.
fn broadcast_at(port: u16) -> Packet {
    Packet {
        destination: MESH_BROADCAST.octets(),
        port,
        ..Packet::sa(b"SKT1")
    }
}

#[rstest]
#[case::at_its_senders_port(broadcast_at(40_000), FROM_1)]
#[case::at_another_port(broadcast_at(6969), FROM_1)]
#[case::to_a_group(Packet::sa(b"SKT1"), None)]
#[case::to_an_eud(
    Packet {
        destination: OWN.octets(),
        ..broadcast_at(40_000)
    },
    None
)]
#[case::its_own(
    Packet {
        source: OWN.octets(),
        ..broadcast_at(40_000)
    },
    None
)]
#[case::tcp(
    Packet {
        protocol: 6,
        ..broadcast_at(40_000)
    },
    None
)]
fn a_broadcasts_reader_takes_the_datagrams_to_the_broadcast_address_on_any_port_from_others(
    #[case] packet: Packet,
    #[case] expected: Option<Ipv4Addr>,
) {
    let bytes = packet.bytes();
    let found = udp_to(&bytes, Takes::Address(MESH_BROADCAST), OWN);
    assert_eq!(found.as_ref().map(|(source, _)| *source), expected);
    if let Some((_, payload)) = found {
        assert_eq!(&bytes[payload], b"SKT1");
    }
}

/// A datagram of 32 bytes to SA.
fn sa_32() -> Vec<u8> {
    Packet::sa(&[7; 32]).bytes()
}

#[rstest]
#[case::nothing(0)]
#[case::a_byte(1)]
#[case::the_ipv4_header_short_of_a_byte(19)]
#[case::the_ipv4_header(20)]
#[case::the_udp_header_short_of_a_byte(27)]
#[case::the_whole_short_of_a_byte(sa_32().len().saturating_sub(1))]
fn a_packet_cut_short_is_not_read(#[case] cut: usize) {
    let bytes = sa_32();
    assert!(udp_to(&bytes, Takes::Group(SA_GROUP), OWN).is_some());
    assert_eq!(udp_to(&bytes[..cut], Takes::Group(SA_GROUP), OWN), None);
}

#[test]
fn a_packet_shorter_than_its_headers_say_is_not_read() {
    let bytes = sa_32();
    // A UDP length beyond the packet's.
    let mut long = bytes.clone();
    long[24..26].copy_from_slice(&100_u16.to_be_bytes());
    assert_eq!(
        udp_to(&long, Takes::Group(SA_GROUP), OWN),
        None,
        "UDP length 100"
    );
    // A UDP length shorter than the IPv4 packet's: the payload is the UDP length's.
    let mut short = bytes.clone();
    short[24..26].copy_from_slice(&(8_u16 + 30).to_be_bytes());
    let (_, payload) = udp_to(&short, Takes::Group(SA_GROUP), OWN).expect("read");
    assert_eq!(&short[payload], &[7; 30]);
    // Bytes after the IPv4 total length (a frame's padding) are not the payload's.
    let mut padded = bytes.clone();
    padded.extend([0xee; 6]);
    let (_, payload) = udp_to(&padded, Takes::Group(SA_GROUP), OWN).expect("read");
    assert_eq!(&padded[payload], &[7; 32]);
}

#[test]
fn an_rtp_header_has_version_2_payload_type_111_and_the_marker_only_on_a_talkspurts_start() {
    let rtp = Rtp {
        talkspurt: Talkspurt::Starts,
        sequence: 0x0102,
        timestamp: 0x0304_0506,
        ssrc: 0x0708_090a,
    };
    let header = Header {
        flow: FlowIndex::from(2),
        seq: 3,
        sent: Duration::from_millis(1500),
    };
    let datagram = PttDatagram::new(rtp, header);
    let bytes = datagram.as_bytes();
    assert_eq!(
        bytes[..RTP_HEADER],
        [0x80, 0xef, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
    );
    let goes = PttDatagram::new(
        Rtp {
            talkspurt: Talkspurt::Goes,
            ..rtp
        },
        header,
    );
    assert_eq!(goes.as_bytes()[..2], [0x80, 111]);
    assert_eq!(
        (bytes.len(), usize::from(RTP_DATAGRAM)),
        (72, 72),
        "12 B of header, 60 B of Opus"
    );
}

#[test]
fn a_ptt_datagrams_opus_payload_starts_with_the_flows_header_and_zeros_fill_it() {
    let header = Header {
        flow: FlowIndex::from(2),
        seq: 3,
        sent: Duration::from_millis(1500),
    };
    let rtp = Rtp {
        talkspurt: Talkspurt::Goes,
        sequence: 0,
        timestamp: 0,
        ssrc: 0,
    };
    let datagram = PttDatagram::new(rtp, header);
    let payload = &datagram.as_bytes()[RTP_HEADER..];
    let mut flow_header = [0; HEADER];
    header.write(&mut flow_header);
    assert_eq!(payload[..HEADER], flow_header);
    assert_eq!(Header::read(payload), Some(header));
    assert_eq!(payload.len(), usize::from(OPUS_PAYLOAD));
    assert!(
        payload[HEADER..].iter().all(|&byte| byte == 0),
        "{payload:?}"
    );
}

#[rstest]
#[case::the_flows_start(1000, ms(0), 1000)]
#[case::a_frame_later(1000, ms(20), 1960)]
#[case::a_second_later(1000, ms(1000), 49_000)]
#[case::after_10_s_of_silence(1000, ms(10_000), 481_000)]
#[case::half_a_tick(1000, Duration::from_micros(10), 1000)]
#[case::past_2_32(u32::MAX - 959, ms(20), 0)]
#[case::a_day_on(0, ms(86_400_000), 4_147_200_000)]
#[case::a_week_on_wrapped(0, ms(604_800_000), 3_260_596_224)]
fn rtp_timestamps_advance_960_a_frame_through_silences_and_wrap(
    #[case] first: u32,
    #[case] since: Duration,
    #[case] expected: u32,
) {
    assert_eq!(rtp_timestamp(first, since), expected);
}

#[test]
fn an_rtcp_report_is_a_sender_report_then_the_talkers_names() {
    let report = Report {
        ssrc: 0x0102_0304,
        node: node_id(7),
        at: Duration::from_millis(1500),
        timestamp: 0x0a0b_0c0d,
        packets: 150,
        octets: 9000,
    };
    let mut expected = vec![
        // SR: version 2, no report blocks, 6 words after the first.
        0x80, 200, 0, 6, //
        1, 2, 3, 4, // SSRC
        0, 0, 0, 1, // NTP seconds: 1
        0x80, 0, 0, 0, // and a half
        0x0a, 0x0b, 0x0c, 0x0d, // RTP timestamp
        0, 0, 0, 150, // packets
        0, 0, 0x23, 0x28, // octets: 9000
        // SDES: one chunk, 6 words after the first.
        0x81, 202, 0, 6, //
        1, 2, 3, 4, // SSRC
        1, 7, // CNAME, 7 bytes
    ];
    expected.extend(b"skein-7");
    expected.extend([2, 7]);
    expected.extend(b"skein-7");
    // END, padded to 32 bits.
    expected.extend([0, 0]);
    assert_eq!(report.packet(), expected);
    // "skein-254": 31 bytes of SDES, padded to 32.
    let long = Report {
        node: node_id(254),
        ..report
    }
    .packet();
    assert_eq!((long.len(), long[31]), (60, 7), "{long:?}");
    assert_eq!(long[57..], [b'4', 0, 0], "the name, END and padding");
    // "skein-10": its items end on a 32-bit boundary, so END takes a word of its own.
    let aligned = Report {
        node: node_id(10),
        ..report
    }
    .packet();
    assert_eq!((aligned.len(), aligned[31]), (60, 7), "{aligned:?}");
    assert_eq!(
        aligned[54..],
        [b'1', b'0', 0, 0, 0, 0],
        "the name, END and padding"
    );
}
