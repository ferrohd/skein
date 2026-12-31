// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of what a data frame carries, with frames and packets built byte by byte from 802.11-2020
//! and `batadv_packet.h`.
#![expect(
    clippy::arithmetic_side_effects,
    reason = "the builders' lengths and counts, on small values; an overflow would fail the test"
)]

use proptest::prelude::*;
use rstest::rstest;

use super::*;
use crate::testbed::airtime::ccmp::{self, Nonce, TemporalKey};
use crate::testbed::airtime::frame::{Body, DataFrame};
use crate::testbed::airtime::recorded;
use crate::testbed::airtime::testing::{mesh24, mutated, recorded_frames};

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
    [
        &[0x01, 15, 50, 0, 0, 0, 0, 9][..],
        &mesh24(1).octets(),
        inner,
    ]
    .concat()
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
    [&[0x40, 15, 50, 3][..], &mesh24(4).octets(), inner].concat()
}

/// batman-adv's 4-address unicast packet (`batadv_unicast_4addr_packet`, 18 bytes) of `subtype`.
fn unicast_4addr(subtype: u8, inner: &[u8]) -> Vec<u8> {
    [
        &[0x42, 15, 50, 3][..],
        &mesh24(4).octets(),
        &mesh24(1).octets(),
        &[subtype, 0],
        inner,
    ]
    .concat()
}

/// An ELP packet's type and batman-adv's version.
const ELP_PACKET: [u8; 2] = [0x03, 15];

#[rstest]
#[case::no_address_extension(
    mesh_frame(0, 0x4305, &ELP_PACKET),
    Msdus::One,
    Mesh::Control,
    Ok(Payload::Batman(Packet::Elp))
)]
#[case::one_address_of_extension(
    mesh_frame(1, 0x4305, &ELP_PACKET),
    Msdus::One,
    Mesh::Control,
    Ok(Payload::Batman(Packet::Elp))
)]
#[case::two_addresses_of_extension(
    mesh_frame(2, 0x4305, &ELP_PACKET),
    Msdus::One,
    Mesh::Control,
    Ok(Payload::Batman(Packet::Elp))
)]
#[case::an_a_msdus_first_subframe_da_sa_and_length_first(
    [&[9; 14][..], &mesh_frame(0, 0x4305, &ELP_PACKET)].concat(),
    Msdus::Aggregate,
    Mesh::Control,
    Ok(Payload::Batman(Packet::Elp))
)]
#[case::a_frame_of_no_mesh_llc_snap_first(
    mesh_frame(0, 0x4305, &ELP_PACKET)[6..].to_vec(),
    Msdus::One,
    Mesh::None,
    Ok(Payload::Batman(Packet::Elp))
)]
#[case::ipv6_on_the_mesh_interface_itself(
    mesh_frame(0, 0x86dd, &[0x60]),
    Msdus::One,
    Mesh::Control,
    Ok(Payload::Other)
)]
#[case::address_extension_mode_3_reserved(
    mesh_frame(3, 0x4305, &ELP_PACKET),
    Msdus::One,
    Mesh::Control,
    Err(NotPlaintext)
)]
#[case::a_reserved_mesh_flag(
    mesh_frame(0x10, 0x4305, &ELP_PACKET),
    Msdus::One,
    Mesh::Control,
    Err(NotPlaintext)
)]
#[case::no_llc_snap_decrypted_with_the_wrong_key(
    [&[0; 6][..], &[0xaa, 0xab, 0x03, 0, 0, 0, 0x43, 0x05]].concat(),
    Msdus::One,
    Mesh::Control,
    Err(NotPlaintext)
)]
#[case::cut_before_its_ethertype(
    mesh_frame(0, 0x4305, &[])[..13].to_vec(),
    Msdus::One,
    Mesh::Control,
    Err(NotPlaintext)
)]
fn a_plaintext_starts_with_mesh_control_and_llc_snap_else_the_key_was_wrong(
    #[case] plain: Vec<u8>,
    #[case] msdus: Msdus,
    #[case] mesh: Mesh,
    #[case] expected: Result<Payload, NotPlaintext>,
) {
    assert_eq!(parse(&plain, msdus, mesh), expected);
}

fn batman_packet(packet: &[u8]) -> Result<Payload, NotPlaintext> {
    parse(&mesh_frame(0, 0x4305, packet), Msdus::One, Mesh::Control)
}

/// A packet of batman-adv's type `t` and version, then two zero bytes.
fn of_type(t: u8) -> Vec<u8> {
    vec![t, 15, 0, 0]
}

/// PTT to its group.
fn ptt() -> Vec<u8> {
    ethernet(group_mac(PTT), 0x0800, &ipv4(0, 17, PTT, 5004))
}

/// A datagram to an EUD.
fn to_eud() -> Vec<u8> {
    ethernet(
        [2, 0x73, 0, 4, 0, 0x0f],
        0x0800,
        &ipv4(0, 17, [10, 73, 4, 100], 40_458),
    )
}

#[rstest]
#[case::elp(vec![0x03, 15], Packet::Elp)]
#[case::ogm2(vec![0x04, 15], Packet::Ogm)]
#[case::ivs_ogm(vec![0x00, 15], Packet::Ogm)]
#[case::a_flooded_broadcast_ping(
    bcast(&ethernet(BROADCAST, 0x0800, &[])),
    Packet::Broadcast(Inner::Group)
)]
#[case::flooded_gossip(bcast(&gossip()), Packet::Broadcast(Inner::Gossip))]
#[case::gossip_to_one_destination(mcast(1, &gossip()), Packet::Multicast(Inner::Gossip))]
#[case::gossip_to_2_with_the_padding(mcast(2, &gossip()), Packet::Multicast(Inner::Gossip))]
#[case::ptt_to_49_destinations(mcast(49, &ptt()), Packet::Multicast(Inner::Group))]
#[case::a_multicast_packet_past_the_first_bytes(
    mcast(3, &[])[..20].to_vec(),
    Packet::Multicast(Inner::Unseen)
)]
#[case::a_unicast_to_an_eud(unicast(&to_eud()), Packet::Unicast(Inner::Individual))]
#[case::a_unicast_copy_of_ptt(unicast(&ptt()), Packet::Unicast(Inner::Group))]
#[case::a_unicast_copy_of_gossip(unicast(&gossip()), Packet::Unicast(Inner::Gossip))]
#[case::a_4_address_unicast_of_user_data(
    unicast_4addr(0x01, &to_eud()),
    Packet::Unicast(Inner::Individual)
)]
#[case::dats_dht_put(unicast_4addr(0x03, &to_eud()), Packet::Other)]
#[case::a_fragment(vec![0x41, 15, 50, 0], Packet::Fragment)]
#[case::icmp(of_type(0x43), Packet::Other)]
#[case::a_unicast_tvlv(of_type(0x44), Packet::Other)]
#[case::network_coding(of_type(0x02), Packet::Other)]
#[case::a_type_batman_adv_reserves(of_type(0x80), Packet::Other)]
#[case::nothing_after_llc_snap(vec![], Packet::Other)]
fn each_batman_packet_type_is_told_and_the_frame_it_carries_found(
    #[case] packet: Vec<u8>,
    #[case] expected: Packet,
) {
    assert_eq!(batman_packet(&packet), Ok(Payload::Batman(expected)));
}

/// An Ethernet frame to the gossip's group of IPv4 `protocol` to `port`, with `options` words of
/// IPv4 options.
fn gossip_frame(protocol: u8, port: u16, options: u8) -> Vec<u8> {
    ethernet(
        group_mac(GOSSIP),
        0x0800,
        &ipv4(options, protocol, GOSSIP, port),
    )
}

/// Gossip with a VLAN tag.
fn vlan_gossip() -> Vec<u8> {
    [
        &group_mac(GOSSIP)[..],
        &[2, 0x73, 0, 1, 0, 0x0f, 0x81, 0x00, 0, 5, 0x08, 0x00],
        &ipv4(0, 17, GOSSIP, 7373),
    ]
    .concat()
}

#[rstest]
#[case::gossip(gossip_frame(17, 7373, 0), Inner::Gossip)]
#[case::with_ipv4_options(gossip_frame(17, 7373, 1), Inner::Gossip)]
#[case::vlan_tagged(vlan_gossip(), Inner::Gossip)]
#[case::tcp_to_the_gossips_group(gossip_frame(6, 7373, 0), Inner::Group)]
#[case::udp_to_another_port_of_the_group(gossip_frame(17, 7374, 0), Inner::Group)]
#[case::udp_to_the_port_of_another_group(
    ethernet(group_mac(PTT), 0x0800, &ipv4(0, 17, PTT, 7373)),
    Inner::Group
)]
fn gossip_is_ipv4_udp_to_its_group_and_port_with_or_without_options_and_a_vlan_tag(
    #[case] frame: Vec<u8>,
    #[case] inner: Inner,
) {
    assert_eq!(
        batman_packet(&mcast(1, &frame)),
        Ok(Payload::Batman(Packet::Multicast(inner)))
    );
}

#[rstest]
#[case::as_far_as_the_port(0, Inner::Gossip)]
#[case::a_byte_short_of_it(1, Inner::Group)]
fn gossip_to_49_destinations_is_seen_within_a_records_512_bytes(
    #[case] short: usize,
    #[case] inner: Inner,
) {
    // The first hop of gossip to every other node of 50: Mesh Control 6, LLC/SNAP 8, the
    // multicast packet's 6 + 4 + 2 + 6 · 49, Ethernet 14, IPv4 20 and the UDP ports 4: 358 bytes
    // of plaintext, of the 472 a 512-byte record has after a 4-address QoS header and CCMP's.
    let plain = mesh_frame(0, 0x4305, &mcast(49, &gossip()));
    let seen = 6 + 8 + (6 + 4 + 2 + 6 * 49) + 14 + 20 + 4;
    assert!(seen <= 512 - 32 - 8);
    assert_eq!(
        parse(&plain[..seen - short], Msdus::One, Mesh::Control),
        Ok(Payload::Batman(Packet::Multicast(inner)))
    );
}

#[rstest]
#[case::elp_to_all(Payload::Batman(Packet::Elp), Addressing::Group, Category::Elp)]
#[case::elp_to_one_a_probe(
    Payload::Batman(Packet::Elp),
    Addressing::Individual,
    Category::ElpProbe
)]
#[case::an_ogm(Payload::Batman(Packet::Ogm), Addressing::Group, Category::Ogm)]
#[case::flooded_gossip(
    Payload::Batman(Packet::Broadcast(Inner::Gossip)),
    Addressing::Group,
    Category::GossipFlood
)]
#[case::gossip_in_a_multicast_packet(
    Payload::Batman(Packet::Multicast(Inner::Gossip)),
    Addressing::Individual,
    Category::Gossip
)]
#[case::a_unicast_copy_of_gossip(
    Payload::Batman(Packet::Unicast(Inner::Gossip)),
    Addressing::Individual,
    Category::GossipCopy
)]
#[case::a_flood(
    Payload::Batman(Packet::Broadcast(Inner::Group)),
    Addressing::Group,
    Category::Flood
)]
#[case::a_flood_of_a_unicast(
    Payload::Batman(Packet::Broadcast(Inner::Individual)),
    Addressing::Group,
    Category::Flood
)]
#[case::a_flood_past_the_first_bytes(
    Payload::Batman(Packet::Broadcast(Inner::Unseen)),
    Addressing::Group,
    Category::Flood
)]
#[case::a_multicast_packet(
    Payload::Batman(Packet::Multicast(Inner::Group)),
    Addressing::Individual,
    Category::Multicast
)]
#[case::a_multicast_packet_past_the_first_bytes(
    Payload::Batman(Packet::Multicast(Inner::Unseen)),
    Addressing::Individual,
    Category::Multicast
)]
#[case::a_multicast_packet_of_a_unicast(
    Payload::Batman(Packet::Multicast(Inner::Individual)),
    Addressing::Individual,
    Category::Multicast
)]
#[case::a_unicast_copy_of_a_multicast(
    Payload::Batman(Packet::Unicast(Inner::Group)),
    Addressing::Individual,
    Category::MulticastCopy
)]
#[case::a_unicast(
    Payload::Batman(Packet::Unicast(Inner::Individual)),
    Addressing::Individual,
    Category::Data
)]
#[case::a_unicast_past_the_first_bytes(
    Payload::Batman(Packet::Unicast(Inner::Unseen)),
    Addressing::Individual,
    Category::Data
)]
#[case::a_fragment(
    Payload::Batman(Packet::Fragment),
    Addressing::Individual,
    Category::Fragment
)]
#[case::icmp(
    Payload::Batman(Packet::Other),
    Addressing::Individual,
    Category::BatmanOther
)]
#[case::not_batman_advs(Payload::Other, Addressing::Group, Category::NonBatman)]
fn each_payload_counts_in_its_category(
    #[case] payload: Payload,
    #[case] addressing: Addressing,
    #[case] expected: Category,
) {
    assert_eq!(category(payload, addressing), expected);
}

#[rstest]
#[case::five_bytes_of_a_groups_address(vec![0x01, 0, 0x5e, 0x49, 0], Inner::Unseen)]
#[case::its_six(vec![0x01, 0, 0x5e, 0x49, 0, 1], Inner::Group)]
#[case::one_stations(vec![0x02, 0x73, 0, 4, 0, 0x0f], Inner::Individual)]
fn a_frame_cut_within_its_destination_is_unseen(#[case] inner: Vec<u8>, #[case] expected: Inner) {
    assert_eq!(
        batman_packet(&unicast(&inner)),
        Ok(Payload::Batman(Packet::Unicast(expected)))
    );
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
    let addressings = recorded_frames()
        .iter()
        .map(|prefix| Addressing::of(DataFrame::parse(prefix).expect("a data frame").receiver))
        .collect::<Vec<_>>();
    for (((plain, msdus, mesh), expected), addressing) in recorded_plaintexts()
        .into_iter()
        .zip(categories)
        .zip(addressings)
    {
        let carried = parse(&plain, msdus, mesh).expect("a plaintext");
        assert_eq!(category(carried, addressing), expected);
    }
}
