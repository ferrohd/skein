// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the frames' categories and data frames' headers, built byte by byte from 802.11-2020.

use proptest::prelude::*;
use skein_common::identity::{MacRole, NodeId};

use super::*;
use crate::testbed::airtime::ccmp::KeyId;
use crate::testbed::airtime::testing::{
    ACTION, AUTHENTICATION, BEACON, BLOCK_ACK_REQUEST, QOS_DATA, QOS_NULL, broadcast, frame,
    mutated, recorded_frames,
};

fn mac(n: u8) -> MacAddress {
    NodeId::new(n).expect("a node ID").mac(MacRole::Mesh24)
}

const BROADCAST: [u8; 6] = [0xff; 6];

/// What `classify` tells of `bytes`: its category, or `None` for a data frame its body tells, and
/// whether it is acknowledged.
fn told(bytes: &[u8]) -> Result<(Option<Category>, bool), ShortFrame> {
    let frame = classify(bytes)?;
    let category = match frame.kind {
        Kind::Known(category) => Some(category),
        Kind::Data(_) => None,
        Kind::Unreadable(e) => panic!("{e}"),
    };
    Ok((category, frame.acknowledged))
}

#[test]
fn each_frame_is_told_by_its_header_and_acknowledged_when_to_one_station() {
    let me = NodeId::new(1).expect("an ID").mac(MacRole::Mesh24);
    let peer = NodeId::new(4).expect("an ID").mac(MacRole::Mesh24);
    let group = MacAddress::new([0x01, 0, 0x5e, 0x49, 0, 1]);
    for (case, bytes, category, acknowledged) in [
        (
            "a beacon",
            frame(BEACON, broadcast(), me, &[0; 12]),
            Some(Category::Beacon),
            false,
        ),
        (
            "SAE's commit",
            frame(AUTHENTICATION, peer, me, &[3, 0, 1, 0]),
            Some(Category::Peering),
            true,
        ),
        (
            "a peering open",
            frame(ACTION, peer, me, &[15, 1]),
            Some(Category::Peering),
            true,
        ),
        (
            "an HWMP action frame",
            frame(ACTION, peer, me, &[13, 1]),
            Some(Category::Management),
            true,
        ),
        (
            "a probe request",
            frame(0x40, broadcast(), me, &[]),
            Some(Category::Management),
            false,
        ),
        (
            "a broadcast",
            frame(QOS_DATA, broadcast(), me, &[0; 8]),
            None,
            false,
        ),
        (
            "to a group other than all",
            frame(QOS_DATA, group, me, &[0; 8]),
            None,
            false,
        ),
        ("a unicast", frame(QOS_DATA, peer, me, &[0; 8]), None, true),
        (
            "a QoS Null",
            frame(QOS_NULL, peer, me, &[]),
            Some(Category::Other),
            true,
        ),
        (
            "a Block Ack Request",
            frame(BLOCK_ACK_REQUEST, peer, me, &[]),
            Some(Category::Other),
            false,
        ),
    ] {
        assert_eq!(told(&bytes), Ok((category, acknowledged)), "{case}");
    }
}

#[test]
fn a_frame_without_its_receiver_or_an_action_frame_without_its_category_is_short() {
    let me = NodeId::new(1).expect("an ID").mac(MacRole::Mesh24);
    assert_eq!(classify(&[0x88, 0, 0, 0, 0xff]), Err(ShortFrame(5)));
    assert_eq!(
        classify(&frame(ACTION, broadcast(), me, &[])),
        Err(ShortFrame(24))
    );
}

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
                assert_eq!(ccmp.pn.get(), 0x0191, "{case}");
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

#[test]
fn a_data_frame_whose_headers_cannot_be_read_is_one_still_acknowledged_when_to_one_station() {
    let full = header(
        0x88,
        0x43,
        mac(4).octets(),
        &[&mac(4).octets()[..], &[0, 1]].concat(),
    );
    for (case, bytes, kind) in [
        ("no QoS Control", full[..31].to_vec(), "data-short"),
        ("no CCMP header", full.clone(), "data-ccmp"),
    ] {
        let frame = classify(&bytes).expect(case);
        let Kind::Unreadable(e) = frame.kind else {
            panic!("{case}: {frame:?}");
        };
        assert_eq!((e.kind(), frame.acknowledged), (kind, true), "{case}");
    }
}

#[test]
fn every_category_is_written_and_read_by_its_name() {
    skein_common::name::assert_text_forms::<Category>(&[
        "beacon",
        "peering",
        "management",
        "elp",
        "elp-probe",
        "ogm",
        "gossip",
        "flood",
        "multicast",
        "data",
        "batman-other",
        "non-batman",
        "undecrypted",
        "other",
    ]);
}

#[test]
fn control_is_req_net_06s_list_and_floods_count_beside_it() {
    let shares = [
        (Category::Beacon, Share::Control),
        (Category::Peering, Share::Control),
        (Category::Management, Share::Rest),
        (Category::Elp, Share::Control),
        (Category::ElpProbe, Share::Control),
        (Category::Ogm, Share::Control),
        (Category::Gossip, Share::Control),
        (Category::Flood, Share::Flood),
        (Category::Multicast, Share::Rest),
        (Category::Data, Share::Rest),
        (Category::BatmanOther, Share::Rest),
        (Category::NonBatman, Share::Rest),
        (Category::Undecrypted, Share::Rest),
        (Category::Other, Share::Rest),
    ];
    assert_eq!(shares.len(), Category::VARIANTS.len(), "every category");
    for (category, share) in shares {
        assert_eq!(category.share(), share, "{category}");
    }
}

/// What every frame classified holds, whatever it was classified from: a data frame is the one
/// [`DataFrame::parse`] reads, and its body is the last of its bytes.
fn classified_as_it_parses(prefix: &[u8]) -> Result<(), TestCaseError> {
    let Ok(frame) = classify(prefix) else {
        prop_assert!(
            prefix.len() <= ACTION_CATEGORY,
            "a frame cut before its category at most"
        );
        return Ok(());
    };
    match frame.kind {
        Kind::Known(_) => {}
        Kind::Data(data) => {
            prop_assert_eq!(DataFrame::parse(prefix), Ok(data));
            let body = match data.body {
                Body::Clear(plain) => plain,
                Body::Protected { ciphertext, .. } => ciphertext,
            };
            prop_assert!(prefix.ends_with(body));
        }
        Kind::Unreadable(e) => prop_assert_eq!(DataFrame::parse(prefix), Err(e)),
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn any_bytes_are_a_short_frame_or_classified_as_they_parse(
        prefix in prop::collection::vec(any::<u8>(), 0..64),
    ) {
        classified_as_it_parses(&prefix)?;
    }

    #[test]
    fn a_recorded_frame_changed_is_a_short_frame_or_classified_as_it_parses(
        prefix in mutated(recorded_frames(), 40),
    ) {
        classified_as_it_parses(&prefix)?;
    }
}
