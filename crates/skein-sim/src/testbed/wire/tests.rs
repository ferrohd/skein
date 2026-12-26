// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the Ethernet, 802.1Q, IPv4 and UDP headers, with frames and packets built byte by byte
//! from RFC 791 and RFC 768.
#![expect(
    clippy::arithmetic_side_effects,
    reason = "the frames' lengths, on small values; an overflow would fail the test"
)]

use proptest::prelude::*;

use super::*;
use crate::testbed::airtime::testing::mutated;

/// ATAK's SA from 10.73.1.100 to 239.2.3.1:6969 with the payload "SKT1": IPv4 without options
/// (20 bytes), UDP (8) and the payload (4).
const SA: [u8; 32] = [
    0x45, 0, 0, 32, // version 4, a header of 5 words; a total length of 32
    0, 1, 0x40, 0, // an ID; Don't Fragment
    1, 17, 0xab, 0xcd, // a TTL of 1; UDP; a header checksum, which nothing checks
    10, 73, 1, 100, // the source
    239, 2, 3, 1, // the destination
    0x9c, 0x40, 0x1b, 0x39, // the ports, 40000 and 6969
    0, 12, 0, 0, // a UDP length of 12; no checksum
    b'S', b'K', b'T', b'1',
];

/// SA with a word of IPv4 options: a header of 6 words, a total length of 36.
fn sa_with_options() -> Vec<u8> {
    [&[0x46, 0, 0, 36][..], &SA[4..20], &[1, 1, 1, 1], &SA[20..]].concat()
}

/// SA with each of `edits`, a byte at an offset.
fn sa_with(edits: &[(usize, u8)]) -> Vec<u8> {
    let mut packet = SA.to_vec();
    for &(at, byte) in edits {
        packet[at] = byte;
    }
    packet
}

fn sa_datagram() -> Datagram {
    Datagram {
        source: Ipv4Addr::new(10, 73, 1, 100),
        destination: SocketAddrV4::new(Ipv4Addr::new(239, 2, 3, 1), 6969),
        payload: 28..32,
    }
}

/// An Ethernet frame to SA's group (RFC 1112) of `packet`, with `tags` before its `ethertype`.
fn frame(tags: &[u8], ethertype: u16, packet: &[u8]) -> Vec<u8> {
    [
        &[0x01, 0, 0x5e, 2, 3, 1][..],
        &[0x02, 0x73, 0, 1, 0, 0x0e],
        tags,
        &ethertype.to_be_bytes(),
        packet,
    ]
    .concat()
}

/// A tag of VLAN 5 (IEEE 802.1Q).
const TAG: [u8; 4] = [0x81, 0x00, 0, 5];

#[test]
fn an_ipv4_packets_udp_datagram_is_its_source_destination_and_payload() {
    let padded = [&SA[..], &[0xee; 6]].concat();
    for (case, packet, expected) in [
        ("SA", SA.to_vec(), Some(sa_datagram())),
        (
            "with a word of options",
            sa_with_options(),
            Some(Datagram {
                payload: 32..36,
                ..sa_datagram()
            }),
        ),
        ("a frame's padding after it", padded, Some(sa_datagram())),
        (
            "a UDP length shorter than the packet's",
            sa_with(&[(25, 10)]),
            Some(Datagram {
                payload: 28..30,
                ..sa_datagram()
            }),
        ),
        ("IPv6", sa_with(&[(0, 0x65)]), None),
        ("a header of 4 words", sa_with(&[(0, 0x44)]), None),
        ("TCP", sa_with(&[(9, 6)]), None),
        ("the first of its fragments", sa_with(&[(6, 0x60)]), None),
        ("a later fragment", sa_with(&[(7, 1)]), None),
        ("a total length past its bytes", sa_with(&[(3, 33)]), None),
        (
            "a total length within its header",
            sa_with(&[(3, 19)]),
            None,
        ),
        ("a UDP length of 0", sa_with(&[(25, 0)]), None),
        (
            "a UDP length short of its header",
            sa_with(&[(25, 7)]),
            None,
        ),
        ("a UDP length past the packet", sa_with(&[(25, 13)]), None),
    ] {
        assert_eq!(udp_datagram(&packet), expected, "{case}");
    }
}

#[test]
fn a_packet_cut_anywhere_has_no_udp_datagram() {
    for cut in 0..SA.len() {
        assert_eq!(udp_datagram(&SA[..cut]), None, "{cut} bytes");
    }
}

#[test]
fn a_frame_shows_where_its_udp_datagram_goes_once_its_ports_are_there() {
    let to = Some(SocketAddrV4::new(Ipv4Addr::new(239, 2, 3, 1), 6969));
    // Its headers as far as UDP's ports: Ethernet 14, a tag 4, IPv4 20 or 24, the ports 4.
    for (case, bytes, through_ports) in [
        ("untagged", frame(&[], 0x0800, &SA), 14 + 20 + 4),
        (
            "with a word of IPv4 options",
            frame(&[], 0x0800, &sa_with_options()),
            14 + 24 + 4,
        ),
        ("tagged", frame(&TAG, 0x0800, &SA), 14 + 4 + 20 + 4),
    ] {
        for cut in 0..=bytes.len() {
            let expected = to.filter(|_| cut >= through_ports);
            assert_eq!(
                udp_destination(&bytes[..cut]),
                expected,
                "{case}: {cut} bytes"
            );
        }
    }
}

#[test]
fn a_frame_of_anything_but_ipv4_udp_shows_no_udp_destination() {
    for (case, bytes) in [
        ("IPv6's EtherType", frame(&[], 0x86dd, &SA)),
        (
            "IPv6 under IPv4's EtherType",
            frame(&[], 0x0800, &sa_with(&[(0, 0x65)])),
        ),
        ("TCP", frame(&[], 0x0800, &sa_with(&[(9, 6)]))),
        (
            "a header of 4 words, shorter than IPv4's",
            frame(&[], 0x0800, &sa_with(&[(0, 0x44)])),
        ),
        (
            "a header of no words",
            frame(&[], 0x0800, &sa_with(&[(0, 0x40)])),
        ),
        (
            "a tag of another EtherType",
            frame(&[0x81, 0x00, 0, 5], 0x0806, &SA),
        ),
        (
            "two tags: only one is read",
            frame(&[TAG, TAG].concat(), 0x0800, &SA),
        ),
    ] {
        assert_eq!(udp_destination(&bytes), None, "{case}");
    }
}

#[test]
fn an_ethernet_header_is_its_destination_source_and_ethertype_in_network_order() {
    let header = Ethernet::new([0xff; 6], [0x02, 0x73, 0, 4, 0, 0x0e], 0x0806);
    assert_eq!(
        header.as_bytes(),
        [
            0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02, 0x73, 0, 4, 0, 0x0e, 0x08, 0x06
        ]
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn any_bytes_hold_a_udp_payload_only_after_its_headers_and_within_them(
        packet in prop::collection::vec(any::<u8>(), 0..64),
    ) {
        if let Some(datagram) = udp_datagram(&packet) {
            prop_assert!(datagram.payload.start >= IPV4_HEADER + UDP_HEADER);
            prop_assert!(datagram.payload.start <= datagram.payload.end);
            prop_assert!(datagram.payload.end <= packet.len());
        }
    }

    #[test]
    fn a_packet_changed_holds_a_udp_payload_only_after_its_headers_and_within_them(
        packet in mutated(vec![SA.to_vec(), sa_with_options()], 28),
    ) {
        if let Some(datagram) = udp_datagram(&packet) {
            prop_assert!(datagram.payload.start >= IPV4_HEADER + UDP_HEADER);
            prop_assert!(datagram.payload.start <= datagram.payload.end);
            prop_assert!(datagram.payload.end <= packet.len());
        }
    }

    #[test]
    fn a_frame_changed_shows_a_udp_destination_only_past_its_headers(
        bytes in mutated(
            vec![frame(&[], 0x0800, &SA), frame(&TAG, 0x0800, &sa_with_options())],
            46,
        ),
    ) {
        if udp_destination(&bytes).is_some() {
            let port = size_of::<u16>();
            prop_assert!(bytes.len() >= ETHERNET_HEADER + IPV4_HEADER + UDP_DESTINATION + port);
        }
    }
}
