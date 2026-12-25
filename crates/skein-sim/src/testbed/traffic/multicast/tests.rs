// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the multicast flows' groups, markings and packets.

use super::*;

fn node(n: u8) -> NodeId {
    NodeId::new(n).expect("a node ID")
}

#[test]
fn talkgroup_n_sends_rtp_to_port_40000_plus_2n_and_rtcp_to_the_next() {
    let at = |group: [u8; 4], port| SocketAddrV4::new(Ipv4Addr::from(group), port);
    for (number, rtp, rtcp) in [
        (1, at([239, 73, 16, 1], 40002), at([239, 73, 16, 1], 40003)),
        (7, at([239, 73, 16, 7], 40014), at([239, 73, 16, 7], 40015)),
        (
            16,
            at([239, 73, 16, 16], 40032),
            at([239, 73, 16, 16], 40033),
        ),
    ] {
        assert_eq!(talkgroup(number), (rtp, rtcp), "talkgroup {number}");
    }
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

#[test]
fn a_packet_socket_reader_takes_only_the_groups_datagrams_from_others() {
    let own = Ipv4Addr::new(10, 73, 7, 100);
    let from_1 = Some(Ipv4Addr::new(10, 73, 1, 100));
    for (case, packet, expected) in [
        ("the group's", Packet::sa(b"SKT1"), from_1),
        (
            "with IP options",
            Packet {
                version_words: 0x46,
                ..Packet::sa(b"SKT1")
            },
            from_1,
        ),
        (
            "another group",
            Packet {
                destination: [224, 10, 10, 1],
                ..Packet::sa(b"SKT1")
            },
            None,
        ),
        (
            "another port",
            Packet {
                port: 17012,
                ..Packet::sa(b"SKT1")
            },
            None,
        ),
        (
            "its own",
            Packet {
                source: own.octets(),
                ..Packet::sa(b"SKT1")
            },
            None,
        ),
        (
            "TCP",
            Packet {
                protocol: 6,
                ..Packet::sa(b"SKT1")
            },
            None,
        ),
        (
            "IPv6",
            Packet {
                version_words: 0x65,
                ..Packet::sa(b"SKT1")
            },
            None,
        ),
        (
            "a header too short",
            Packet {
                version_words: 0x44,
                ..Packet::sa(b"SKT1")
            },
            None,
        ),
        (
            "a first fragment",
            Packet {
                fragment: 0x2000,
                ..Packet::sa(b"SKT1")
            },
            None,
        ),
        (
            "a later fragment",
            Packet {
                fragment: 0x0001,
                ..Packet::sa(b"SKT1")
            },
            None,
        ),
    ] {
        let bytes = packet.bytes();
        let found = udp_to(&bytes, SA_GROUP, own);
        assert_eq!(
            found.as_ref().map(|(source, _)| *source),
            expected,
            "{case}"
        );
        if let Some((_, payload)) = found {
            assert_eq!(&bytes[payload], b"SKT1", "{case}");
        }
    }
}

#[test]
fn a_packet_shorter_than_its_headers_say_is_not_read() {
    let own = Ipv4Addr::new(10, 73, 7, 100);
    let bytes = Packet::sa(&[7; 32]).bytes();
    assert!(udp_to(&bytes, SA_GROUP, own).is_some());
    for cut in [0, 1, 19, 20, 27, bytes.len() - 1] {
        assert_eq!(udp_to(&bytes[..cut], SA_GROUP, own), None, "{cut} bytes");
    }
    // A UDP length beyond the packet's.
    let mut long = bytes.clone();
    long[24..26].copy_from_slice(&100_u16.to_be_bytes());
    assert_eq!(udp_to(&long, SA_GROUP, own), None, "UDP length 100");
    // A UDP length shorter than the IPv4 packet's: the payload is the UDP length's.
    let mut short = bytes.clone();
    short[24..26].copy_from_slice(&(8_u16 + 30).to_be_bytes());
    let (_, payload) = udp_to(&short, SA_GROUP, own).expect("read");
    assert_eq!(&short[payload], &[7; 30]);
    // Bytes after the IPv4 total length (a frame's padding) are not the payload's.
    let mut padded = bytes.clone();
    padded.extend([0xee; 6]);
    let (_, payload) = udp_to(&padded, SA_GROUP, own).expect("read");
    assert_eq!(&padded[payload], &[7; 32]);
}

#[test]
fn an_rtp_header_has_version_2_payload_type_111_and_the_marker_only_on_a_talkspurts_start() {
    let mut datagram = [0xff; 14];
    let rtp = Rtp {
        talkspurt: Talkspurt::Starts,
        sequence: 0x0102,
        timestamp: 0x0304_0506,
        ssrc: 0x0708_090a,
    };
    rtp.write(&mut datagram);
    assert_eq!(
        datagram,
        [0x80, 0xef, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0xff, 0xff]
    );
    Rtp {
        talkspurt: Talkspurt::Goes,
        ..rtp
    }
    .write(&mut datagram);
    assert_eq!(datagram[..2], [0x80, 111]);
    assert_eq!(
        usize::from(RTP_DATAGRAM),
        72,
        "12 B of header, 60 B of Opus"
    );
}

#[test]
fn rtp_timestamps_advance_960_a_frame_through_silences_and_wrap() {
    let ms = Duration::from_millis;
    for (case, first, since, expected) in [
        ("the flow's start", 1000, ms(0), 1000),
        ("a frame later", 1000, ms(20), 1960),
        ("a second later", 1000, ms(1000), 49_000),
        ("after 10 s of silence", 1000, ms(10_000), 481_000),
        ("half a tick", 1000, Duration::from_micros(10), 1000),
        ("past 2^32", u32::MAX - 959, ms(20), 0),
        ("a day on", 0, ms(86_400_000), 4_147_200_000),
        ("a week on, wrapped", 0, ms(604_800_000), 3_260_596_224),
    ] {
        assert_eq!(rtp_timestamp(first, since), expected, "{case}");
    }
}

#[test]
fn an_rtcp_report_is_a_sender_report_then_the_talkers_names() {
    let report = Report {
        ssrc: 0x0102_0304,
        node: node(7),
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
        node: node(254),
        ..report
    }
    .packet();
    assert_eq!((long.len(), long[31]), (60, 7), "{long:?}");
    assert_eq!(long[57..], [b'4', 0, 0], "the name, END and padding");
    // "skein-10": its items end on a 32-bit boundary, so END takes a word of its own.
    let aligned = Report {
        node: node(10),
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
