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
    for (case, bytes, kind, acknowledged) in [
        (
            "a beacon",
            frame(BEACON, broadcast(), me, &[0; 12]),
            Kind::Known(Category::Beacon),
            false,
        ),
        (
            "SAE's commit",
            frame(AUTHENTICATION, peer, me, &[3, 0, 1, 0]),
            Kind::Known(Category::Peering),
            true,
        ),
        (
            "a peering open",
            frame(ACTION, peer, me, &[15, 1]),
            Kind::Known(Category::Peering),
            true,
        ),
        (
            "an HWMP action frame",
            frame(ACTION, peer, me, &[13, 1]),
            Kind::Known(Category::Management),
            true,
        ),
        (
            "a probe request",
            frame(0x40, broadcast(), me, &[]),
            Kind::Known(Category::Management),
            false,
        ),
        (
            "a broadcast",
            frame(QOS_DATA, broadcast(), me, &[0; 8]),
            Kind::Data,
            false,
        ),
        (
            "a unicast",
            frame(QOS_DATA, peer, me, &[0; 8]),
            Kind::Data,
            true,
        ),
        (
            "a QoS Null",
            frame(QOS_NULL, peer, me, &[]),
            Kind::Known(Category::Other),
            true,
        ),
        (
            "a Block Ack Request",
            frame(BLOCK_ACK_REQUEST, peer, me, &[]),
            Kind::Known(Category::Other),
            false,
        ),
    ] {
        assert_eq!(classify(&bytes), Ok(Frame { kind, acknowledged }), "{case}");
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
