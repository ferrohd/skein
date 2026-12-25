// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of node identity and addressing: the 04 §9 address plan, the deterministic MACs, the
//! `node-id-v1` suggestion against golden vectors from the independent Python reference
//! (`tools/node-id-reference`, kept current by `checks.rust-fixtures`), and the mesh name.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;

use proptest::prelude::*;
use serde_json::Value as Json;
use strum::VariantArray;

use super::*;
use crate::fixtures::NODE_ID_V1_JSON;
use crate::regulatory::Band;
use crate::testing::{mac, node_id};

#[test]
fn node_ids_are_1_to_254() {
    for (n, ok) in [
        (0, false),
        (1, true),
        (254, true),
        (255, false),
        (-1, false),
        (i64::MAX, false),
    ] {
        assert_eq!(NodeId::try_from(n).is_ok(), ok, "node ID {n}");
    }
    let all: Vec<u8> = NodeId::all().map(NodeId::get).collect();
    assert_eq!(all, (1..=254).collect::<Vec<_>>());
}

#[test]
fn a_node_id_out_of_range_names_the_range() {
    for n in [0, 255, -1, i64::MAX] {
        assert_eq!(
            NodeId::try_from(n).map_err(|e| e.to_string()),
            Err(format!("node ID must be 1–254, got {n}")),
            "{n}"
        );
    }
}

#[test]
fn the_address_plan_matches_04_section_9() {
    for (n, management, first, last) in [
        (1, [10, 73, 1, 1], [10, 73, 1, 100], [10, 73, 1, 199]),
        (
            254,
            [10, 73, 254, 1],
            [10, 73, 254, 100],
            [10, 73, 254, 199],
        ),
    ] {
        let id = node_id(n);
        assert_eq!(id.management_ip(), Ipv4Addr::from(management), "N = {n}");
        assert_eq!(id.eud_dhcp_pool().first(), Ipv4Addr::from(first), "N = {n}");
        assert_eq!(id.eud_dhcp_pool().last(), Ipv4Addr::from(last), "N = {n}");
    }
    assert_eq!(MESH_SUBNET.to_string(), "10.73.0.0/16");
    assert_eq!(SERVICE_IP, Ipv4Addr::new(10, 73, 255, 254));
}

#[test]
fn the_bridge_has_the_management_address_with_the_mesh_subnets_prefix() {
    for (n, text) in [
        (1, "10.73.1.1/16"),
        (7, "10.73.7.1/16"),
        (254, "10.73.254.1/16"),
    ] {
        let bridge = node_id(n).bridge_address();
        assert_eq!(bridge.to_string(), text, "N = {n}");
        assert_eq!(bridge.address(), node_id(n).management_ip(), "N = {n}");
        assert_eq!(bridge.prefix_length(), 16, "N = {n}");
    }
}

#[test]
fn every_node_address_is_in_the_mesh_subnet_and_none_is_the_service_ip() {
    let mut seen = BTreeSet::new();
    for id in NodeId::all() {
        let pool = id.eud_dhcp_pool();
        for address in [id.management_ip(), pool.first(), pool.last()] {
            assert!(MESH_SUBNET.contains(address), "{id}: {address}");
            assert_ne!(address, SERVICE_IP, "{id}");
        }
        assert!(!pool.contains(id.management_ip()), "{id}");
        assert!(!pool.contains(SERVICE_IP), "{id}");
        assert!(
            seen.insert(id.management_ip()),
            "{id}: management IP unique"
        );
    }
    assert!(MESH_SUBNET.contains(SERVICE_IP));
}

#[test]
fn the_pool_holds_hosts_100_to_199() {
    let pool = node_id(7).eud_dhcp_pool();
    for (host, inside) in [
        (99, false),
        (100, true),
        (150, true),
        (199, true),
        (200, false),
    ] {
        assert_eq!(
            pool.contains(Ipv4Addr::new(10, 73, 7, host)),
            inside,
            "host {host}"
        );
    }
    assert!(
        !pool.contains(Ipv4Addr::new(10, 73, 8, 150)),
        "another node's pool"
    );
}

#[test]
fn prefixes_contain_exactly_their_range() {
    for (address, inside) in [
        ([10, 73, 0, 0], true),
        ([10, 73, 255, 255], true),
        ([10, 72, 255, 255], false),
        ([10, 74, 0, 0], false),
        ([11, 73, 0, 1], false),
    ] {
        let address = Ipv4Addr::from(address);
        assert_eq!(MESH_SUBNET.contains(address), inside, "{address}");
    }
    let everything = Ipv4Prefix::new(Ipv4Addr::UNSPECIFIED, 0);
    assert!(everything.contains(Ipv4Addr::BROADCAST));
    let host = Ipv4Prefix::new(SERVICE_IP, 32);
    assert!(host.contains(SERVICE_IP));
    assert!(!host.contains(Ipv4Addr::new(10, 73, 255, 253)));
    assert_eq!(MESH_SUBNET.network(), Ipv4Addr::new(10, 73, 0, 0));
    assert_eq!(MESH_SUBNET.prefix_length(), 16);
}

#[test]
#[should_panic(expected = "host bits set")]
fn a_prefix_with_host_bits_is_refused() {
    let prefix = Ipv4Prefix::new(Ipv4Addr::new(10, 73, 0, 1), 16);
    unreachable!("{prefix:?} was built");
}

#[test]
#[should_panic(expected = "length above 32")]
fn a_prefix_longer_than_32_bits_is_refused() {
    let prefix = Ipv4Prefix::new(Ipv4Addr::UNSPECIFIED, 33);
    unreachable!("{prefix:?} was built");
}

/// Position of each variant in `VARIANTS`; the exhaustive match stops compiling when one is added.
fn role_index(role: MacRole) -> usize {
    match role {
        MacRole::Mesh24 => 0,
        MacRole::Mesh5 => 1,
        MacRole::Bridge => 2,
        MacRole::UsbDevice => 3,
        MacRole::UsbHostFallback => 4,
    }
}

#[test]
fn the_macs_match_04_section_9() {
    let id = node_id(0x2a);
    for (role, text) in [
        (MacRole::Mesh24, "02:73:00:2a:00:24"),
        (MacRole::Mesh5, "02:73:00:2a:00:05"),
        (MacRole::Bridge, "02:73:00:2a:00:01"),
        (MacRole::UsbDevice, "02:73:00:2a:00:0e"),
        (MacRole::UsbHostFallback, "02:73:00:2a:00:0f"),
    ] {
        assert_eq!(id.mac(role).to_string(), text, "{role:?}");
    }
    for (i, &role) in MacRole::VARIANTS.iter().enumerate() {
        assert_eq!(role_index(role), i, "MacRole::VARIANTS order");
    }
}

#[test]
fn every_skein_mac_decodes_to_its_node_and_role() {
    let mut seen = BTreeSet::new();
    for id in NodeId::all() {
        for &role in MacRole::VARIANTS {
            let address = id.mac(role);
            assert_eq!(address.decode(), Some((id, role)), "{address}");
            assert!(address.is_locally_administered(), "{address}");
            assert!(!address.is_multicast(), "{address}");
            assert!(seen.insert(address), "{address} unique");
        }
    }
    assert_eq!(seen.len(), 254 * MacRole::VARIANTS.len());
}

#[test]
fn foreign_macs_do_not_decode() {
    for text in [
        "03:73:00:07:00:24", // multicast
        "00:73:00:07:00:24", // globally administered
        "02:74:00:07:00:24", // other prefix
        "02:73:01:07:00:24", // other prefix
        "02:73:00:00:00:24", // node 0
        "02:73:00:ff:00:24", // node 255
        "02:73:00:07:01:24", // fifth octet not zero
        "02:73:00:07:00:06", // unknown role
        "ff:ff:ff:ff:ff:ff",
    ] {
        assert_eq!(mac(text).decode(), None, "{text}");
    }
}

#[test]
fn each_band_has_its_mesh_role_and_only_the_mesh_roles_have_a_band() {
    for (role, band) in [
        (MacRole::Mesh24, Some(Band::Mesh24)),
        (MacRole::Mesh5, Some(Band::Mesh5)),
        (MacRole::Bridge, None),
        (MacRole::UsbDevice, None),
        (MacRole::UsbHostFallback, None),
    ] {
        assert_eq!(role.band(), band, "{role:?}");
        if let Some(band) = band {
            assert_eq!(MacRole::mesh(band), role, "{band}");
        }
    }
    for (band, text) in [
        (Band::Mesh24, "02:73:00:2a:00:24"),
        (Band::Mesh5, "02:73:00:2a:00:05"),
    ] {
        assert_eq!(
            node_id(0x2a).mac(MacRole::mesh(band)).to_string(),
            text,
            "{band}"
        );
    }
}

#[test]
fn only_mesh_macs_name_an_originator() {
    let id = node_id(9);
    for &role in MacRole::VARIANTS {
        let expected = match role {
            MacRole::Mesh24 | MacRole::Mesh5 => Some(id),
            MacRole::Bridge | MacRole::UsbDevice | MacRole::UsbHostFallback => None,
        };
        assert_eq!(NodeId::from_originator(id.mac(role)), expected, "{role:?}");
    }
    assert_eq!(NodeId::from_originator(mac("00:11:22:33:44:55")), None);
}

#[test]
fn mac_bits_follow_ieee_802() {
    for (text, multicast, local) in [
        ("00:11:22:33:44:55", false, false),
        ("02:11:22:33:44:55", false, true),
        ("01:00:5e:00:00:01", true, false),
        ("ff:ff:ff:ff:ff:ff", true, true),
    ] {
        let address = mac(text);
        assert_eq!(address.is_multicast(), multicast, "{text}");
        assert_eq!(address.is_locally_administered(), local, "{text}");
    }
}

#[test]
fn mac_text_is_six_pairs_of_hex_digits() {
    assert_eq!(
        mac("0A:bC:00:ff:10:2d").octets(),
        [0x0a, 0xbc, 0x00, 0xff, 0x10, 0x2d]
    );
    for text in [
        "",
        "02:73:00:07:00",
        "02:73:00:07:00:24:01",
        "02:73:00:07:00:24:",
        "2:73:00:07:00:24",
        "002:73:00:07:00:24",
        "02-73-00-07-00-24",
        "0273.0007.0024",
        "027300070024",
        "02:73:00:07:00:g4",
        "02:73:00:07:00:+4",
        " 02:73:00:07:00:24",
        "02:73:00:07:00:24 ",
    ] {
        assert!(text.parse::<MacAddress>().is_err(), "{text:?}");
    }
}

#[test]
fn machine_ids_are_32_lowercase_hex_digits() {
    let valid = "0123456789abcdef0123456789abcdef";
    for (content, expected) in [
        (valid.to_owned(), Ok(())),
        (format!("{valid}\n"), Ok(())),
        (format!("{valid}\n\n"), Err("machine-id-malformed")),
        (format!("{valid}\r\n"), Err("machine-id-malformed")),
        (format!(" {valid}"), Err("machine-id-malformed")),
        (valid.to_uppercase(), Err("machine-id-malformed")),
        (valid[..31].to_owned(), Err("machine-id-malformed")),
        (format!("{valid}0"), Err("machine-id-malformed")),
        (
            "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
            Err("machine-id-malformed"),
        ),
        (format!("{}g", &valid[..31]), Err("machine-id-malformed")),
        (String::new(), Err("machine-id-malformed")),
        (
            "uninitialized\n".to_owned(),
            Err("machine-id-uninitialized"),
        ),
        ("uninitialized".to_owned(), Err("machine-id-uninitialized")),
        ("0".repeat(32), Err("machine-id-zero")),
    ] {
        let parsed = MachineId::from_file_content(content.as_bytes());
        assert_eq!(
            parsed.as_ref().map(|_| ()).map_err(MachineIdError::kind),
            expected,
            "{content:?}"
        );
    }
    let id: MachineId = valid.parse().expect("valid");
    assert_eq!(hex::encode(id.bytes()), valid);
}

#[test]
fn read_machine_id_reads_the_file_and_keeps_io_errors() {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = tmp.path();
    let path = dir.join("machine-id");
    std::fs::write(&path, "4c4c4544003910808054b4c04f4b3232\n").expect("write");
    let id = read_machine_id(&path).expect("valid file");
    assert_eq!(hex::encode(id.bytes()), "4c4c4544003910808054b4c04f4b3232");
    let missing = read_machine_id(&dir.join("absent")).expect_err("no file");
    assert_eq!(missing.kind(), "machine-id-io");
    assert!(std::error::Error::source(&missing).is_some());
}

#[test]
fn soc_uids_are_never_empty() {
    assert_eq!(SocUid::try_from(Vec::new()), Err(SocUidError));
    let uid = SocUid::try_from(vec![0x0b, 0x54]).expect("non-empty");
    assert_eq!(uid.bytes(), [0x0b, 0x54]);
}

#[test]
fn golden_vectors_of_the_python_reference_match() {
    let vectors: Json = serde_json::from_str(NODE_ID_V1_JSON).expect("fixture is JSON");
    assert_eq!(vectors["algorithm"], "node-id-v1");
    let cases = vectors["cases"].as_array().expect("cases");
    let mut ends = BTreeSet::new();
    for case in cases {
        let input = case["input"].as_str().expect("input");
        let hardware = match case["kind"].as_str().expect("kind") {
            "machine-id" => HardwareId::Machine(input.parse().expect("valid machine ID")),
            "soc-uid" => HardwareId::Soc(
                SocUid::try_from(hex::decode(input).expect("hex")).expect("non-empty"),
            ),
            other => panic!("unknown kind {other}"),
        };
        let expected = u8::try_from(case["nodeId"].as_u64().expect("nodeId")).expect("u8");
        assert_eq!(
            hex::encode(hardware.bytes()),
            case["hardwareHex"].as_str().expect("hardwareHex"),
            "{input}"
        );
        assert_eq!(suggest(&hardware).get(), expected, "{input}");
        ends.insert(expected);
    }
    assert!(
        ends.contains(&1) && ends.contains(&254),
        "the vectors cover both ends"
    );
}

/// χ² critical value for 253 degrees of freedom at α = 0.001 (Wilson–Hilferty: 328.3).
const CHI2_CRITICAL_DF253: f64 = 328.3;

#[test]
fn suggestions_are_uniform_over_many_machine_ids() {
    const PER_ID: u32 = 200;
    let samples = 254 * PER_ID;
    let mut counts = [0u32; 254];
    for i in 0..samples {
        let id: MachineId = format!("{:032x}", 0x5eed_0000_u64 + u64::from(i))
            .parse()
            .expect("valid machine ID");
        counts[usize::from(suggest(&HardwareId::Machine(id)).get() - 1)] += 1;
    }
    let expected = f64::from(PER_ID);
    let chi2: f64 = counts
        .iter()
        .map(|&c| (f64::from(c) - expected).powi(2) / expected)
        .sum();
    assert!(chi2 < CHI2_CRITICAL_DF253, "χ² = {chi2:.1}");
}

#[test]
fn mesh_name_limit_leaves_room_for_the_prefix() {
    let longest = "a".repeat(26);
    let name = MeshName::try_from(longest).expect("26 bytes is allowed");
    assert_eq!(name.mesh_id().as_bytes().len(), 32);
    assert!(MeshName::try_from("a".repeat(27)).is_err());
    // Multi-byte UTF-8 counts in bytes: 13 × "é" (2 bytes each) = 26 bytes.
    assert!(MeshName::try_from("é".repeat(13)).is_ok());
    assert!(MeshName::try_from("é".repeat(14)).is_err());
}

#[test]
fn the_nfc_and_nfd_forms_of_one_name_are_different_meshes() {
    let nfc = MeshName::try_from("caf\u{E9}".to_owned()).expect("NFC is accepted");
    let nfd = MeshName::try_from("cafe\u{301}".to_owned()).expect("NFD is accepted");
    assert_ne!(nfc.mesh_id(), nfd.mesh_id());
}

proptest! {
    #[test]
    fn mac_text_round_trips(octets: [u8; 6], upper: bool) {
        let address = MacAddress::new(octets);
        let text = address.to_string();
        let text = if upper { text.to_uppercase() } else { text };
        prop_assert_eq!(text.parse::<MacAddress>(), Ok(address));
    }

    /// No input makes hex panic, which we rely on (ADR-081). Random input is rarely decoded past
    /// its first pair of digits; text of hex digits and a few others gets further.
    #[test]
    fn any_text_is_a_mac_or_refused(
        text: String,
        bytes: Vec<u8>,
        digits in "([0-9A-Fa-fg+]{0,3}:){0,6}[0-9A-Fa-fg+]{0,3}",
    ) {
        for text in [text, String::from_utf8_lossy(&bytes).into_owned(), digits] {
            #[expect(clippy::let_underscore_must_use, reason = "only that it returns is tested")]
            let _ = text.parse::<MacAddress>();
        }
    }

    #[test]
    fn decoding_inverts_encoding(octets: [u8; 6]) {
        let address = MacAddress::new(octets);
        if let Some((id, role)) = address.decode() {
            prop_assert_eq!(id.mac(role), address);
        }
    }

    #[test]
    fn machine_id_text_round_trips(bytes: [u8; 16]) {
        prop_assume!(bytes != [0; 16]);
        let text = hex::encode(bytes);
        let id: MachineId = text.parse().expect("valid");
        prop_assert_eq!(id.bytes(), &bytes);
    }

    /// No input makes hex panic, which we rely on (ADR-081). Random input is rarely decoded past
    /// its first pair of digits; text of hex digits and a few others gets further.
    #[test]
    fn any_content_is_a_machine_id_or_refused(
        text: String,
        bytes: Vec<u8>,
        digits in "[0-9a-fg+]{30,34}\n?",
    ) {
        for content in [text.as_bytes(), &bytes, digits.as_bytes()] {
            #[expect(clippy::let_underscore_must_use, reason = "only that it returns is tested")]
            let _ = MachineId::from_file_content(content);
        }
    }
}
