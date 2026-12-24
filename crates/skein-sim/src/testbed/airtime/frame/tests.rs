// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the frames' categories.

use skein_common::config::NodeId;
use skein_common::identity::MacRole;

use super::*;
use crate::testbed::airtime::testing::{
    ACTION, AUTHENTICATION, BEACON, BLOCK_ACK_REQUEST, QOS_DATA, QOS_NULL, broadcast, frame,
};

#[test]
fn each_frame_is_told_by_its_header_and_acknowledged_when_to_one_station() {
    let me = NodeId::new(1).expect("an ID").mac(MacRole::Mesh24);
    let peer = NodeId::new(4).expect("an ID").mac(MacRole::Mesh24);
    for (case, bytes, category, acknowledged) in [
        (
            "a beacon",
            frame(BEACON, broadcast(), me, &[0; 12]),
            Category::Beacon,
            false,
        ),
        (
            "SAE's commit",
            frame(AUTHENTICATION, peer, me, &[3, 0, 1, 0]),
            Category::Peering,
            true,
        ),
        (
            "a peering open",
            frame(ACTION, peer, me, &[15, 1]),
            Category::Peering,
            true,
        ),
        (
            "an HWMP action frame",
            frame(ACTION, peer, me, &[13, 1]),
            Category::Management,
            true,
        ),
        (
            "a probe request",
            frame(0x40, broadcast(), me, &[]),
            Category::Management,
            false,
        ),
        (
            "a broadcast",
            frame(QOS_DATA, broadcast(), me, &[0; 8]),
            Category::GroupData,
            false,
        ),
        (
            "a unicast",
            frame(QOS_DATA, peer, me, &[0; 8]),
            Category::UnicastData,
            true,
        ),
        (
            "a QoS Null",
            frame(QOS_NULL, peer, me, &[]),
            Category::Other,
            true,
        ),
        (
            "a Block Ack Request",
            frame(BLOCK_ACK_REQUEST, peer, me, &[]),
            Category::Other,
            false,
        ),
    ] {
        assert_eq!(
            classify(&bytes),
            Ok(Frame {
                category,
                acknowledged
            }),
            "{case}"
        );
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

#[test]
fn every_category_is_written_and_read_by_its_name() {
    skein_common::name::assert_text_forms::<Category>(&[
        "beacon",
        "peering",
        "management",
        "group-data",
        "unicast-data",
        "other",
    ]);
}
