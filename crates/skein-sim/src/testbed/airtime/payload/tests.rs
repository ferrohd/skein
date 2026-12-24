// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of what a data frame carries, with frames and packets built byte by byte from 802.11-2020
//! and `batadv_packet.h`.
#![expect(
    clippy::arithmetic_side_effects,
    reason = "the builders' lengths and counts, on small values; an overflow would fail the test"
)]

use proptest::prelude::*;
use skein_common::identity::{MacRole, NodeId};

use super::*;
use crate::testbed::airtime::ccmp::{self, Nonce, TemporalKey};
use crate::testbed::airtime::frame::{Body, DataFrame};
use crate::testbed::airtime::recorded;
use crate::testbed::airtime::testing::{mutated, recorded_frames};

fn mac(n: u8) -> MacAddress {
    NodeId::new(n).expect("a node ID").mac(MacRole::Mesh24)
}

const BROADCAST: [u8; 6] = [0xff; 6];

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
        ("a fragment", vec![0x41, 15, 50, 0], Packet::Fragment),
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
            Category::MulticastCopy,
        ),
        (
            "a unicast",
            batman(Packet::Unicast(Inner::Individual)),
            one,
            Category::Data,
        ),
        (
            "a unicast past the first bytes",
            batman(Packet::Unicast(Inner::Unseen)),
            one,
            Category::Data,
        ),
        (
            "a fragment",
            batman(Packet::Fragment),
            one,
            Category::Fragment,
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

#[test]
fn a_frame_cut_within_its_destination_is_unseen() {
    for (case, inner, expected) in [
        (
            "five bytes of a group's address",
            vec![0x01, 0, 0x5e, 0x49, 0],
            Inner::Unseen,
        ),
        ("its six", vec![0x01, 0, 0x5e, 0x49, 0, 1], Inner::Group),
        (
            "one station's",
            vec![0x02, 0x73, 0, 4, 0, 0x0f],
            Inner::Individual,
        ),
    ] {
        assert_eq!(
            batman_packet(&unicast(&inner)),
            Ok(Payload::Batman(Packet::Unicast(expected))),
            "{case}"
        );
    }
}

/// The plaintexts of the recorded frames, each opened with the recorded key that gives one, with
/// how their MSDUs are carried.
fn recorded_plaintexts() -> Vec<(Vec<u8>, Msdus, Mesh)> {
    recorded_frames()
        .iter()
        .map(|prefix| {
            let frame = DataFrame::parse(prefix).expect("a data frame");
            let Body::Protected { ccmp, ciphertext } = frame.body else {
                panic!("protected");
            };
            let nonce = Nonce {
                priority: frame.priority,
                transmitter: frame.transmitter,
                pn: ccmp.pn,
            };
            recorded::KEYS
                .iter()
                .map(|&(.., key)| {
                    let key = TemporalKey::from_hex(key).expect("a key");
                    ccmp::decrypt(&key, nonce, ciphertext)
                })
                .find(|plain| parse(plain, frame.msdus, frame.mesh).is_ok())
                .map(|plain| (plain, frame.msdus, frame.mesh))
                .expect("a key opens it")
        })
        .collect()
}

fn msdus() -> impl Strategy<Value = Msdus> {
    prop::sample::select(vec![Msdus::One, Msdus::Aggregate])
}

fn meshes() -> impl Strategy<Value = Mesh> {
    prop::sample::select(vec![Mesh::Control, Mesh::None])
}

/// What every plaintext read holds: a batman-adv packet, or another `EtherType`, behind LLC/SNAP.
fn read_or_refused(plain: &[u8], msdus: Msdus, mesh: Mesh) -> Result<(), TestCaseError> {
    if parse(plain, msdus, mesh).is_ok() {
        prop_assert!(plain.windows(SNAP.len()).any(|window| window == SNAP));
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn any_bytes_are_no_plaintext_or_what_they_carry(
        plain in prop::collection::vec(any::<u8>(), 0..64),
        msdus in msdus(),
        mesh in meshes(),
    ) {
        read_or_refused(&plain, msdus, mesh)?;
    }

    #[test]
    fn a_recorded_plaintext_changed_is_no_plaintext_or_what_it_carries(
        plain in mutated(recorded_plaintexts().into_iter().map(|(plain, ..)| plain).collect(), 64),
        msdus in msdus(),
        mesh in meshes(),
    ) {
        read_or_refused(&plain, msdus, mesh)?;
    }
}

#[test]
fn every_recorded_plaintext_is_read_into_its_frames_category() {
    let categories = recorded::FRAMES.iter().map(|&(_, category, _)| category);
    let receivers = recorded_frames()
        .iter()
        .map(|prefix| DataFrame::parse(prefix).expect("a data frame").receiver)
        .collect::<Vec<_>>();
    for (((plain, msdus, mesh), expected), receiver) in recorded_plaintexts()
        .into_iter()
        .zip(categories)
        .zip(receivers)
    {
        let carried = parse(&plain, msdus, mesh).expect("a plaintext");
        assert_eq!(category(carried, receiver), expected);
    }
}
