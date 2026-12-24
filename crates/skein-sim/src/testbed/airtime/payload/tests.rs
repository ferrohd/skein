// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of what a data frame carries, with frames and packets built byte by byte from 802.11-2020
//! and `batadv_packet.h`.
#![expect(
    clippy::arithmetic_side_effects,
    reason = "the builders' lengths and counts, on small values; an overflow would fail the test"
)]

use skein_common::config::NodeId;
use skein_common::identity::MacRole;

use super::*;
use crate::testbed::airtime::ccmp::KeyId;

fn mac(n: u8) -> MacAddress {
    NodeId::new(n).expect("a node ID").mac(MacRole::Mesh24)
}

const BROADCAST: [u8; 6] = [0xff; 6];

/// A data frame's header: frame control `control` and `flags`, three addresses, sequence control,
/// then `rest` (Address 4, `QoS` Control, HT Control as the case needs).
fn header(control: u8, flags: u8, receiver: [u8; 6], rest: &[u8]) -> Vec<u8> {
    let mut out = vec![control, flags, 0, 0];
    out.extend(receiver);
    out.extend(mac(1).octets());
    out.extend(mac(1).octets());
    out.extend([0x30, 0x00]);
    out.extend(rest);
    out
}

#[test]
fn a_data_header_says_its_addresses_priority_msdus_mesh_and_body() {
    let ccmp = [0x91, 0x01, 0, 0x60, 0, 0, 0, 0];
    let with = |mut frame: Vec<u8>, tail: &[u8]| {
        frame.extend(tail);
        frame
    };
    let four = mac(4).octets();
    for (case, frame, receiver, priority, msdus, mesh, body) in [
        (
            "a mesh broadcast: From DS, QoS with Mesh Control, protected",
            with(
                header(0x88, 0x42, BROADCAST, &[0, 1]),
                &[ccmp, [7; 8]].concat(),
            ),
            MacAddress::new(BROADCAST),
            Priority::of_qos_control(0),
            Msdus::One,
            Mesh::Control,
            Some(&[7; 8][..]),
        ),
        (
            "a mesh unicast: 4 addresses, TID 6",
            with(
                header(0x88, 0x43, four, &[&four[..], &[6, 1]].concat()),
                &[ccmp, [7; 8]].concat(),
            ),
            mac(4),
            Priority::of_qos_control(6),
            Msdus::One,
            Mesh::Control,
            Some(&[7; 8][..]),
        ),
        (
            "an A-MSDU with +HTC: 4 bytes of HT Control after QoS Control",
            with(
                header(0x88, 0xc3, four, &[&four[..], &[0x85, 1], &[9; 4]].concat()),
                &[ccmp, [7; 8]].concat(),
            ),
            mac(4),
            Priority::of_qos_control(5),
            Msdus::Aggregate,
            Mesh::Control,
            Some(&[7; 8][..]),
        ),
        (
            "a QoS data frame of no mesh: Mesh Control Present clear",
            with(
                header(0x88, 0x42, BROADCAST, &[2, 0]),
                &[ccmp, [7; 8]].concat(),
            ),
            MacAddress::new(BROADCAST),
            Priority::of_qos_control(2),
            Msdus::One,
            Mesh::None,
            Some(&[7; 8][..]),
        ),
        (
            "a data frame without QoS, in the clear",
            with(header(0x08, 0x02, BROADCAST, &[]), &[1, 2, 3]),
            MacAddress::new(BROADCAST),
            Priority::NONE,
            Msdus::One,
            Mesh::None,
            None,
        ),
    ] {
        let parsed = DataFrame::parse(&frame).expect(case);
        assert_eq!(
            (
                parsed.receiver,
                parsed.transmitter,
                parsed.priority,
                parsed.msdus,
                parsed.mesh
            ),
            (receiver, mac(1), priority, msdus, mesh),
            "{case}"
        );
        match (parsed.body, body) {
            (Body::Protected { ccmp, ciphertext }, Some(expected)) => {
                assert_eq!(ccmp.key_id, KeyId::new(1).expect("ID"), "{case}");
                assert_eq!(ccmp.pn, 0x0191, "{case}");
                assert_eq!(ciphertext, expected, "{case}");
            }
            (Body::Clear(plain), None) => assert_eq!(plain, [1, 2, 3], "{case}"),
            (got, _) => panic!("{case}: {got:?}"),
        }
    }
}

#[test]
fn a_data_header_cut_short_or_a_protected_frame_without_its_ccmp_header_is_refused() {
    let full = header(
        0x88,
        0x43,
        BROADCAST,
        &[&mac(4).octets()[..], &[0, 1]].concat(),
    );
    for (case, frame, kind) in [
        ("no transmitter", full[..12].to_vec(), "data-short"),
        ("no QoS Control", full[..31].to_vec(), "data-short"),
        ("no CCMP header", full.clone(), "data-ccmp"),
        (
            "WEP's IV, without Ext IV",
            [&full[..], &[1, 2, 3, 0x40, 0, 0, 0, 0]].concat(),
            "data-ccmp",
        ),
    ] {
        let refused = DataFrame::parse(&frame).expect_err(case);
        assert_eq!(refused.kind(), kind, "{case}: {refused}");
    }
}

/// Mesh Control with Address Extension Mode `extension` (and `flags`'s other bits), LLC/SNAP and
/// `ethertype`, then `rest`.
fn mesh_frame(flags: u8, ethertype: u16, rest: &[u8]) -> Vec<u8> {
    let mut out = vec![flags, 0x1f, 7, 0, 0, 0];
    out.extend(std::iter::repeat_n(0x02, 6 * usize::from(flags & 3)));
    out.extend([0xaa, 0xaa, 0x03, 0, 0, 0]);
    out.extend(ethertype.to_be_bytes());
    out.extend(rest);
    out
}

/// An Ethernet frame to `destination` of `ethertype`, then `rest`.
fn ethernet(destination: [u8; 6], ethertype: u16, rest: &[u8]) -> Vec<u8> {
    let mut out = destination.to_vec();
    out.extend([0x02, 0x73, 0, 1, 0, 0x0f]);
    out.extend(ethertype.to_be_bytes());
    out.extend(rest);
    out
}

/// IPv4 (RFC 791) with `options` 4-byte words of options, of `protocol` to `destination`, then
/// UDP's ports to `port`.
fn ipv4(options: u8, protocol: u8, destination: [u8; 4], port: u16) -> Vec<u8> {
    let mut out = vec![
        0x45 + options,
        0xa0,
        0,
        36,
        0,
        0,
        0x40,
        0,
        1,
        protocol,
        0,
        0,
    ];
    out.extend([10, 73, 1, 1]);
    out.extend(destination);
    out.extend(std::iter::repeat_n(1, 4 * usize::from(options)));
    out.extend(40_000_u16.to_be_bytes());
    out.extend(port.to_be_bytes());
    out.extend([0, 16, 0, 0]);
    out
}

/// IPv4 multicast's Ethernet group of `group` (RFC 1112).
fn group_mac([_, b, c, d]: [u8; 4]) -> [u8; 6] {
    [0x01, 0, 0x5e, b & 0x7f, c, d]
}

const GOSSIP: [u8; 4] = [239, 73, 0, 1];
const PTT: [u8; 4] = [239, 73, 16, 1];

fn gossip() -> Vec<u8> {
    ethernet(group_mac(GOSSIP), 0x0800, &ipv4(0, 17, GOSSIP, 7373))
}

/// batman-adv's broadcast packet (`batadv_bcast_packet`, 14 bytes) of `inner`.
fn bcast(inner: &[u8]) -> Vec<u8> {
    [&[0x01, 15, 50, 0, 0, 0, 0, 9][..], &mac(1).octets(), inner].concat()
}

/// batman-adv's multicast packet (`batadv_mcast_packet`) to `destinations` originators, with its
/// tracker TVLV (`batadv_tvlv_mcast_tracker`, 2 bytes of padding for an even count:
/// `batadv_mcast_forw_packet_hdrlen`), of `inner`.
fn mcast(destinations: u16, inner: &[u8]) -> Vec<u8> {
    let padding = if destinations.is_multiple_of(2) { 2 } else { 0 };
    let tracker = 2 + 6 * destinations + padding;
    let mut out = vec![0x05, 15, 50, 0];
    out.extend((4 + tracker).to_be_bytes());
    out.extend([0x07, 1]);
    out.extend(tracker.to_be_bytes());
    out.extend(destinations.to_be_bytes());
    for n in 0..destinations {
        out.extend([
            0x02,
            0x73,
            0,
            u8::try_from(n % 250).expect("a node") + 2,
            0,
            0x24,
        ]);
    }
    out.extend(std::iter::repeat_n(0, usize::from(padding)));
    out.extend(inner);
    out
}

/// batman-adv's unicast packet (`batadv_unicast_packet`, 10 bytes) of `inner`.
fn unicast(inner: &[u8]) -> Vec<u8> {
    [&[0x40, 15, 50, 3][..], &mac(4).octets(), inner].concat()
}

/// batman-adv's 4-address unicast packet (`batadv_unicast_4addr_packet`, 18 bytes) of `subtype`.
fn unicast_4addr(subtype: u8, inner: &[u8]) -> Vec<u8> {
    [
        &[0x42, 15, 50, 3][..],
        &mac(4).octets(),
        &mac(1).octets(),
        &[subtype, 0],
        inner,
    ]
    .concat()
}

#[test]
fn a_plaintext_starts_with_mesh_control_and_llc_snap_else_the_key_was_wrong() {
    let elp = [0x03, 15];
    for (case, plain, msdus, mesh, expected) in [
        (
            "no address extension",
            mesh_frame(0, 0x4305, &elp),
            Msdus::One,
            Mesh::Control,
            Ok(Payload::Batman(Packet::Elp)),
        ),
        (
            "one address of extension",
            mesh_frame(1, 0x4305, &elp),
            Msdus::One,
            Mesh::Control,
            Ok(Payload::Batman(Packet::Elp)),
        ),
        (
            "two addresses of extension",
            mesh_frame(2, 0x4305, &elp),
            Msdus::One,
            Mesh::Control,
            Ok(Payload::Batman(Packet::Elp)),
        ),
        (
            "an A-MSDU's first subframe: DA, SA and length first",
            [&[9; 14][..], &mesh_frame(0, 0x4305, &elp)].concat(),
            Msdus::Aggregate,
            Mesh::Control,
            Ok(Payload::Batman(Packet::Elp)),
        ),
        (
            "a frame of no mesh: LLC/SNAP first",
            mesh_frame(0, 0x4305, &elp)[6..].to_vec(),
            Msdus::One,
            Mesh::None,
            Ok(Payload::Batman(Packet::Elp)),
        ),
        (
            "IPv6 on the mesh interface itself",
            mesh_frame(0, 0x86dd, &[0x60]),
            Msdus::One,
            Mesh::Control,
            Ok(Payload::Other),
        ),
        (
            "address extension mode 3, reserved",
            mesh_frame(3, 0x4305, &elp),
            Msdus::One,
            Mesh::Control,
            Err(NotPlaintext),
        ),
        (
            "a reserved mesh flag",
            mesh_frame(0x10, 0x4305, &elp),
            Msdus::One,
            Mesh::Control,
            Err(NotPlaintext),
        ),
        (
            "no LLC/SNAP: decrypted with the wrong key",
            [&[0; 6][..], &[0xaa, 0xab, 0x03, 0, 0, 0, 0x43, 0x05]].concat(),
            Msdus::One,
            Mesh::Control,
            Err(NotPlaintext),
        ),
        (
            "cut before its EtherType",
            mesh_frame(0, 0x4305, &[])[..13].to_vec(),
            Msdus::One,
            Mesh::Control,
            Err(NotPlaintext),
        ),
    ] {
        assert_eq!(parse(&plain, msdus, mesh), expected, "{case}");
    }
}

fn batman_packet(packet: &[u8]) -> Result<Payload, NotPlaintext> {
    parse(&mesh_frame(0, 0x4305, packet), Msdus::One, Mesh::Control)
}

#[test]
fn each_batman_packet_type_is_told_and_the_frame_it_carries_found() {
    let other = |t: u8| vec![t, 15, 0, 0];
    let ptt = ethernet(group_mac(PTT), 0x0800, &ipv4(0, 17, PTT, 5004));
    let to_eud = ethernet(
        [2, 0x73, 0, 4, 0, 0x0f],
        0x0800,
        &ipv4(0, 17, [10, 73, 4, 100], 40_458),
    );
    for (case, packet, expected) in [
        ("ELP", vec![0x03, 15], Packet::Elp),
        ("OGM2", vec![0x04, 15], Packet::Ogm),
        ("IV's OGM", vec![0x00, 15], Packet::Ogm),
        (
            "a flooded broadcast ping",
            bcast(&ethernet(BROADCAST, 0x0800, &[])),
            Packet::Broadcast(Inner::Group),
        ),
        (
            "flooded gossip",
            bcast(&gossip()),
            Packet::Broadcast(Inner::Gossip),
        ),
        (
            "gossip to one destination",
            mcast(1, &gossip()),
            Packet::Multicast(Inner::Gossip),
        ),
        (
            "gossip to 2, with the padding",
            mcast(2, &gossip()),
            Packet::Multicast(Inner::Gossip),
        ),
        (
            "PTT to 49 destinations",
            mcast(49, &ptt),
            Packet::Multicast(Inner::Group),
        ),
        (
            "a multicast packet past the first bytes",
            mcast(3, &[])[..20].to_vec(),
            Packet::Multicast(Inner::Unseen),
        ),
        (
            "a unicast to an EUD",
            unicast(&to_eud),
            Packet::Unicast(Inner::Individual),
        ),
        (
            "a unicast copy of PTT",
            unicast(&ptt),
            Packet::Unicast(Inner::Group),
        ),
        (
            "a unicast copy of gossip",
            unicast(&gossip()),
            Packet::Unicast(Inner::Gossip),
        ),
        (
            "a 4-address unicast of user data",
            unicast_4addr(0x01, &to_eud),
            Packet::Unicast(Inner::Individual),
        ),
        ("DAT's DHT_PUT", unicast_4addr(0x03, &to_eud), Packet::Other),
        (
            "a fragment",
            vec![0x41, 15, 50, 0],
            Packet::Unicast(Inner::Unseen),
        ),
        ("ICMP", other(0x43), Packet::Other),
        ("a unicast TVLV", other(0x44), Packet::Other),
        ("network coding", other(0x02), Packet::Other),
        ("a type batman-adv reserves", other(0x80), Packet::Other),
        ("nothing after LLC/SNAP", vec![], Packet::Other),
    ] {
        assert_eq!(
            batman_packet(&packet),
            Ok(Payload::Batman(expected)),
            "{case}"
        );
    }
}

#[test]
fn gossip_is_ipv4_udp_to_its_group_and_port_with_or_without_options_and_a_vlan_tag() {
    let gossip_frame = |protocol, port, options| {
        ethernet(
            group_mac(GOSSIP),
            0x0800,
            &ipv4(options, protocol, GOSSIP, port),
        )
    };
    let vlan_gossip = [
        &group_mac(GOSSIP)[..],
        &[2, 0x73, 0, 1, 0, 0x0f, 0x81, 0x00, 0, 5, 0x08, 0x00],
        &ipv4(0, 17, GOSSIP, 7373),
    ]
    .concat();
    for (case, frame, inner) in [
        ("gossip", gossip_frame(17, 7373, 0), Inner::Gossip),
        (
            "with IPv4 options",
            gossip_frame(17, 7373, 1),
            Inner::Gossip,
        ),
        ("VLAN-tagged", vlan_gossip, Inner::Gossip),
        (
            "TCP to the gossip's group",
            gossip_frame(6, 7373, 0),
            Inner::Group,
        ),
        (
            "UDP to another port of the group",
            gossip_frame(17, 7374, 0),
            Inner::Group,
        ),
        (
            "UDP to the port of another group",
            ethernet(group_mac(PTT), 0x0800, &ipv4(0, 17, PTT, 7373)),
            Inner::Group,
        ),
    ] {
        assert_eq!(
            batman_packet(&mcast(1, &frame)),
            Ok(Payload::Batman(Packet::Multicast(inner))),
            "{case}"
        );
    }
}

#[test]
fn gossip_to_49_destinations_is_seen_within_a_records_512_bytes() {
    // The first hop of gossip to every other node of 50: Mesh Control 6, LLC/SNAP 8, the
    // multicast packet's 6 + 4 + 2 + 6 · 49, Ethernet 14, IPv4 20 and the UDP ports 4: 358 bytes
    // of plaintext, of the 472 a 512-byte record has after a 4-address QoS header and CCMP's.
    let plain = mesh_frame(0, 0x4305, &mcast(49, &gossip()));
    let seen = 6 + 8 + (6 + 4 + 2 + 6 * 49) + 14 + 20 + 4;
    assert!(seen <= 512 - 32 - 8);
    for (case, bytes, inner) in [
        ("as far as the port", seen, Inner::Gossip),
        ("a byte short of it", seen - 1, Inner::Group),
    ] {
        assert_eq!(
            parse(&plain[..bytes], Msdus::One, Mesh::Control),
            Ok(Payload::Batman(Packet::Multicast(inner))),
            "{case}"
        );
    }
}

#[test]
fn each_payload_counts_in_its_category() {
    let group = MacAddress::new(BROADCAST);
    let one = mac(4);
    let batman = Payload::Batman;
    for (case, payload, receiver, expected) in [
        ("ELP to all", batman(Packet::Elp), group, Category::Elp),
        (
            "ELP to one: a probe",
            batman(Packet::Elp),
            one,
            Category::ElpProbe,
        ),
        ("an OGM", batman(Packet::Ogm), group, Category::Ogm),
        (
            "flooded gossip",
            batman(Packet::Broadcast(Inner::Gossip)),
            group,
            Category::Gossip,
        ),
        (
            "gossip in a multicast packet",
            batman(Packet::Multicast(Inner::Gossip)),
            one,
            Category::Gossip,
        ),
        (
            "a unicast copy of gossip",
            batman(Packet::Unicast(Inner::Gossip)),
            one,
            Category::Gossip,
        ),
        (
            "a flood",
            batman(Packet::Broadcast(Inner::Group)),
            group,
            Category::Flood,
        ),
        (
            "a flood of a unicast",
            batman(Packet::Broadcast(Inner::Individual)),
            group,
            Category::Flood,
        ),
        (
            "a flood past the first bytes",
            batman(Packet::Broadcast(Inner::Unseen)),
            group,
            Category::Flood,
        ),
        (
            "a multicast packet",
            batman(Packet::Multicast(Inner::Group)),
            one,
            Category::Multicast,
        ),
        (
            "a multicast packet past the first bytes",
            batman(Packet::Multicast(Inner::Unseen)),
            one,
            Category::Multicast,
        ),
        (
            "a multicast packet of a unicast",
            batman(Packet::Multicast(Inner::Individual)),
            one,
            Category::Multicast,
        ),
        (
            "a unicast copy of a multicast",
            batman(Packet::Unicast(Inner::Group)),
            one,
            Category::Multicast,
        ),
        (
            "a unicast",
            batman(Packet::Unicast(Inner::Individual)),
            one,
            Category::Data,
        ),
        (
            "a fragment",
            batman(Packet::Unicast(Inner::Unseen)),
            one,
            Category::Data,
        ),
        ("ICMP", batman(Packet::Other), one, Category::BatmanOther),
        (
            "not batman-adv's",
            Payload::Other,
            group,
            Category::NonBatman,
        ),
    ] {
        assert_eq!(category(payload, receiver), expected, "{case}");
    }
}
