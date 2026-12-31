// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the frames' categories and data frames' headers, built byte by byte from 802.11-2020.

use proptest::prelude::*;
use rstest::rstest;
use skein_common::identity::MacRole;
use skein_common::testing::node_id;

use super::*;
use crate::testbed::airtime::ccmp::KeyId;
use crate::testbed::airtime::testing::{
    ACTION, AUTHENTICATION, BEACON, BLOCK_ACK_REQUEST, EXTENSION, QOS_DATA, QOS_NULL, broadcast,
    frame, mesh24, mutated, recorded_frames,
};

const BROADCAST: [u8; 6] = [0xff; 6];

/// What `classify` tells of `bytes`: its kind, or `None` for a data frame with data, which its
/// body tells, and its addressing.
fn told(bytes: &[u8]) -> Result<(Option<Kind<'_>>, Addressing), ShortFrame> {
    let frame = classify(bytes)?;
    let kind = match frame.kind {
        Kind::Data(_) => None,
        Kind::Unreadable(e) => panic!("{e}"),
        known @ (Kind::Management(_) | Kind::Control | Kind::Extension | Kind::NoData) => {
            Some(known)
        }
    };
    Ok((kind, frame.addressing))
}

#[rstest]
#[case::a_beacon(
    frame(BEACON, broadcast(), mesh24(1), &[0; 12]),
    Some(Kind::Management(ManagementCategory::Beacon)),
    Addressing::Group
)]
#[case::saes_commit(
    frame(AUTHENTICATION, mesh24(4), mesh24(1), &[3, 0, 1, 0]),
    Some(Kind::Management(ManagementCategory::Peering)),
    Addressing::Individual
)]
#[case::a_peering_open(
    frame(ACTION, mesh24(4), mesh24(1), &[15, 1]),
    Some(Kind::Management(ManagementCategory::Peering)),
    Addressing::Individual
)]
#[case::an_hwmp_action_frame(
    frame(ACTION, mesh24(4), mesh24(1), &[13, 1]),
    Some(Kind::Management(ManagementCategory::Management)),
    Addressing::Individual
)]
#[case::a_probe_request(
    frame(0x40, broadcast(), mesh24(1), &[]),
    Some(Kind::Management(ManagementCategory::Management)),
    Addressing::Group
)]
#[case::a_broadcast(
    frame(QOS_DATA, broadcast(), mesh24(1), &[0; 8]),
    None,
    Addressing::Group
)]
#[case::to_a_group_other_than_all(
    frame(QOS_DATA, MacAddress::new([0x01, 0, 0x5e, 0x49, 0, 1]), mesh24(1), &[0; 8]),
    None,
    Addressing::Group
)]
#[case::a_unicast(
    frame(QOS_DATA, mesh24(4), mesh24(1), &[0; 8]),
    None,
    Addressing::Individual
)]
#[case::a_qos_null(
    frame(QOS_NULL, mesh24(4), mesh24(1), &[]),
    Some(Kind::NoData),
    Addressing::Individual
)]
#[case::a_block_ack_request(
    frame(BLOCK_ACK_REQUEST, mesh24(4), mesh24(1), &[]),
    Some(Kind::Control),
    Addressing::Individual
)]
#[case::an_extension_frame(
    frame(EXTENSION, mesh24(4), mesh24(1), &[]),
    Some(Kind::Extension),
    Addressing::Individual
)]
fn each_frame_is_told_by_its_header_with_its_type_and_whom_it_goes_to(
    #[case] bytes: Vec<u8>,
    #[case] kind: Option<Kind<'static>>,
    #[case] addressing: Addressing,
) {
    assert_eq!(told(&bytes), Ok((kind, addressing)));
}

#[rstest]
#[case::a_beacon(ManagementCategory::Beacon, "beacon")]
#[case::peering(ManagementCategory::Peering, "peering")]
#[case::any_other(ManagementCategory::Management, "management")]
fn a_management_frames_category_is_the_airtimes_of_its_name(
    #[case] category: ManagementCategory,
    #[case] name: &str,
) {
    assert_eq!(Category::from(category).to_string(), name);
}

#[test]
fn a_frame_without_its_receiver_or_an_action_frame_without_its_category_is_short() {
    let me = node_id(1).mac(MacRole::Mesh24);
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
    out.extend(mesh24(1).octets());
    out.extend(mesh24(1).octets());
    out.extend([0x30, 0x00]);
    out.extend(rest);
    out
}

/// A CCMP header of Key ID 1 and PN 0x0191.
const CCMP: [u8; 8] = [0x91, 0x01, 0, 0x60, 0, 0, 0, 0];

/// `frame`, then `tail`.
fn with(mut frame: Vec<u8>, tail: &[u8]) -> Vec<u8> {
    frame.extend(tail);
    frame
}

#[rstest]
#[case::a_mesh_broadcast_from_ds_qos_with_mesh_control_protected(
    with(header(0x88, 0x42, BROADCAST, &[0, 1]), &[CCMP, [7; 8]].concat()),
    MacAddress::new(BROADCAST),
    Priority::of_qos_control(0),
    Msdus::One,
    Mesh::Control,
    Some(&[7; 8][..])
)]
#[case::a_mesh_unicast_4_addresses_tid_6(
    with(
        header(0x88, 0x43, mesh24(4).octets(), &[&mesh24(4).octets()[..], &[6, 1]].concat()),
        &[CCMP, [7; 8]].concat()
    ),
    mesh24(4),
    Priority::of_qos_control(6),
    Msdus::One,
    Mesh::Control,
    Some(&[7; 8][..])
)]
#[case::an_a_msdu_with_htc_4_bytes_of_ht_control_after_qos_control(
    with(
        header(
            0x88,
            0xc3,
            mesh24(4).octets(),
            &[&mesh24(4).octets()[..], &[0x85, 1], &[9; 4]].concat()
        ),
        &[CCMP, [7; 8]].concat()
    ),
    mesh24(4),
    Priority::of_qos_control(5),
    Msdus::Aggregate,
    Mesh::Control,
    Some(&[7; 8][..])
)]
#[case::a_qos_data_frame_of_no_mesh_mesh_control_present_clear(
    with(header(0x88, 0x42, BROADCAST, &[2, 0]), &[CCMP, [7; 8]].concat()),
    MacAddress::new(BROADCAST),
    Priority::of_qos_control(2),
    Msdus::One,
    Mesh::None,
    Some(&[7; 8][..])
)]
#[case::a_data_frame_without_qos_in_the_clear(
    with(header(0x08, 0x02, BROADCAST, &[]), &[1, 2, 3]),
    MacAddress::new(BROADCAST),
    Priority::NONE,
    Msdus::One,
    Mesh::None,
    None
)]
fn a_data_header_says_its_addresses_priority_msdus_mesh_and_body(
    #[case] frame: Vec<u8>,
    #[case] receiver: MacAddress,
    #[case] priority: Priority,
    #[case] msdus: Msdus,
    #[case] mesh: Mesh,
    #[case] body: Option<&[u8]>,
) {
    let parsed = DataFrame::parse(&frame).expect("a data frame");
    assert_eq!(
        (
            parsed.receiver,
            parsed.transmitter,
            parsed.priority,
            parsed.msdus,
            parsed.mesh
        ),
        (receiver, mesh24(1), priority, msdus, mesh)
    );
    match (parsed.body, body) {
        (Body::Protected { ccmp, ciphertext }, Some(expected)) => {
            assert_eq!(ccmp.key_id, KeyId::new(1).expect("ID"));
            assert_eq!(ccmp.pn.get(), 0x0191);
            assert_eq!(ciphertext, expected);
        }
        (Body::Clear(plain), None) => assert_eq!(plain, [1, 2, 3]),
        (got, _) => panic!("{got:?}"),
    }
}

/// A protected mesh data frame's header to `receiver`, of 4 addresses and `QoS` Control, without
/// its CCMP header.
fn protected_header(receiver: [u8; 6]) -> Vec<u8> {
    header(
        0x88,
        0x43,
        receiver,
        &[&mesh24(4).octets()[..], &[0, 1]].concat(),
    )
}

#[rstest]
#[case::no_transmitter(protected_header(BROADCAST)[..12].to_vec(), "data-short")]
#[case::no_qos_control(protected_header(BROADCAST)[..31].to_vec(), "data-short")]
#[case::no_ccmp_header(protected_header(BROADCAST), "data-ccmp")]
#[case::weps_iv_without_ext_iv(
    [&protected_header(BROADCAST)[..], &[1, 2, 3, 0x40, 0, 0, 0, 0]].concat(),
    "data-ccmp"
)]
fn a_data_header_cut_short_or_a_protected_frame_without_its_ccmp_header_is_refused(
    #[case] frame: Vec<u8>,
    #[case] kind: &str,
) {
    let refused = DataFrame::parse(&frame).expect_err("refused");
    assert_eq!(refused.kind(), kind, "{refused}");
}

#[rstest]
#[case::no_qos_control(protected_header(mesh24(4).octets())[..31].to_vec(), "data-short")]
#[case::no_ccmp_header(protected_header(mesh24(4).octets()), "data-ccmp")]
fn a_data_frame_whose_headers_cannot_be_read_is_still_a_data_frame_to_its_receiver(
    #[case] bytes: Vec<u8>,
    #[case] kind: &str,
) {
    let frame = classify(&bytes).expect("a frame");
    let Kind::Unreadable(e) = frame.kind else {
        panic!("{frame:?}");
    };
    assert_eq!((e.kind(), frame.addressing), (kind, Addressing::Individual));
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
        Kind::Management(_) | Kind::Control | Kind::Extension | Kind::NoData => {}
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
