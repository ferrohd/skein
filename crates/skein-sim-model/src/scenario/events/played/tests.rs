// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a played event's row: every kind written as its columns and read back, and the columns
//! no writer writes refused.

use rstest::rstest;
use skein_common::testing::node_id;
use strum::VariantArray;

use super::*;

/// Each kind's row as the events' writer fills it (node 1; a link's peer, 2; the band of a radar,
/// a jammer or a one-band link event) reads back as an event of that kind, on what it acted on,
/// with that band, whose columns are the row's.
#[test]
fn every_event_kind_reads_back_from_its_rows_columns() {
    let (one, two) = (node_id(1), node_id(2));
    let link = Acted::Link(Link::new(one, two).expect("two nodes"));
    for &kind in EventKind::VARIANTS {
        let rows: &[(Option<NodeId>, Option<Band>, Acted)] = match kind {
            EventKind::LinkCut
            | EventKind::LinkRestore
            | EventKind::LinkDegrade
            | EventKind::LinkGray => &[
                (Some(two), None, link),
                (Some(two), Some(Band::Mesh24), link),
            ],
            EventKind::Radar => &[(None, Some(Band::Mesh5), Acted::Node(one))],
            EventKind::JamBand => &[(None, Some(Band::Mesh24), Acted::Node(one))],
            EventKind::NodeDown
            | EventKind::NodeUp
            | EventKind::Crash
            | EventKind::Reboot
            | EventKind::UplinkDown
            | EventKind::UplinkUp
            | EventKind::UplinkUnreachable
            | EventKind::EudAttach
            | EventKind::EudDetach => &[(None, None, Acted::Node(one))],
        };
        for &(peer, band, on) in rows {
            let played = Played::read(kind, one, peer, band).expect("read");
            assert_eq!(
                (played.kind(), played.on(), played.band()),
                (kind, on, band),
                "{kind}"
            );
            assert_eq!(
                played.columns(),
                (one, peer, band),
                "{kind}: its row's columns"
            );
        }
    }
}

#[rstest]
#[case::a_link_event_without_its_peer(
    EventKind::LinkCut,
    None,
    None,
    PlayedError::NoPeer(EventKind::LinkCut)
)]
#[case::a_link_to_itself(EventKind::LinkCut, Some(1), None, PlayedError::NotALink(node_id(1)))]
#[case::a_nodes_event_with_a_peer(
    EventKind::Crash,
    Some(2),
    None,
    PlayedError::Peer(EventKind::Crash)
)]
#[case::a_nodes_event_with_a_band(
    EventKind::EudAttach,
    None,
    Some(Band::Mesh24),
    PlayedError::Band(EventKind::EudAttach)
)]
#[case::a_jammer_without_its_band(
    EventKind::JamBand,
    None,
    None,
    PlayedError::NoBand(EventKind::JamBand)
)]
#[case::a_radar_on_mesh24(EventKind::Radar, None, Some(Band::Mesh24), PlayedError::NotMesh5)]
#[case::a_radar_on_no_band(EventKind::Radar, None, None, PlayedError::NotMesh5)]
fn a_row_whose_columns_its_kind_does_not_fill_so_is_refused(
    #[case] kind: EventKind,
    #[case] peer: Option<u8>,
    #[case] band: Option<Band>,
    #[case] expected: PlayedError,
) {
    assert_eq!(
        Played::read(kind, node_id(1), peer.map(node_id), band),
        Err(expected)
    );
}
