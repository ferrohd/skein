// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the ports' types: what goes in a namespace placed only in its own, the medium's watch,
//! and the port error's texts and labels.

use rstest::rstest;
use skein_common::testing::node_id;
use skein_sim_model::scenario::EudLink;
use strum::VariantArray as _;

use super::*;
use crate::testbed::netlink::NetlinkSocket;
use crate::testbed::plan::{LinkState, NODE_EUD_PORT, Plan};

/// Node 1 with an attached EUD, node 4 without one.
fn plan() -> Plan {
    Plan::of_nodes([(node_id(1), Some(EudLink::Attached)), (node_id(4), None)])
}

/// Node 1's namespace.
const OWN: Netns = Netns::Node(node_id(1));
/// Node 1's EUD's namespace.
const EUD: Netns = Netns::Eud(node_id(1));

/// Node 1's EUD link in [`plan`].
fn link() -> EudVeth {
    plan().nodes()[0].eud_link().expect("node 1 has an EUD")
}

/// What goes in `own` refused in `given`.
const fn misplaced(own: Netns, given: Netns) -> Result<(), Misplaced> {
    Err(Misplaced { own, given })
}

#[rstest]
#[case::node_1s_eud_port_in_its_namespace(OWN, link().node_end(), Ok(()))]
#[case::the_euds_end_in_the_euds_namespace(EUD, link().eud_end(), Ok(()))]
#[case::the_euds_end_in_node_1s_namespace(OWN, link().eud_end(), misplaced(EUD, OWN))]
#[case::node_1s_eud_port_in_the_euds_namespace(EUD, link().node_end(), misplaced(OWN, EUD))]
#[case::node_1s_mesh5_radio_in_its_namespace(OWN, plan().nodes()[0].radios()[1], Ok(()))]
#[case::node_1s_mesh24_radio_in_its_euds_namespace(
    EUD,
    plan().nodes()[0].radios()[0],
    misplaced(OWN, EUD)
)]
#[case::node_4s_radio_in_node_1s_namespace(
    OWN,
    plan().nodes()[1].radios()[0],
    misplaced(Netns::Node(node_id(4)), OWN)
)]
#[case::node_1_in_its_namespace(OWN, plan().nodes()[0].clone(), Ok(()))]
#[case::node_4_in_node_1s_namespace(
    OWN,
    plan().nodes()[1].clone(),
    misplaced(Netns::Node(node_id(4)), OWN)
)]
fn what_goes_in_a_namespace_is_placed_only_in_its_own(
    #[case] given: Netns,
    #[case] what: impl InNetns,
    #[case] expected: Result<(), Misplaced>,
) {
    assert_eq!(NetnsFd::fake(given).place(what).map(drop), expected);
}

#[test]
fn an_eud_link_with_each_end_in_its_own_namespace_is_placed() {
    let link = EudVeth::new(node_id(1), EudLink::Attached);
    let (own, eud) = (Netns::Node(node_id(1)), Netns::Eud(node_id(1)));
    let (own_fd, eud_fd) = (NetnsFd::fake(own), NetnsFd::fake(eud));
    let placed = PlacedVeth::new(link, &own_fd, &eud_fd).expect("each end in its own");
    let ends = placed
        .ends()
        .map(|end| (end.get().netns(), end.netns().netns()));
    assert_eq!(ends, [(own, own), (eud, eud)]);
    assert_eq!(placed.node(), node_id(1));
}

#[rstest]
#[case::swapped(EUD, OWN, (OWN, EUD))]
#[case::another_nodes_eud(OWN, Netns::Eud(node_id(4)), (EUD, Netns::Eud(node_id(4))))]
fn an_eud_link_is_placed_only_with_each_end_in_its_own_namespace(
    #[case] node: Netns,
    #[case] eud: Netns,
    #[case] expected: (Netns, Netns),
) {
    let link = EudVeth::new(node_id(1), EudLink::Attached);
    let (node_fd, eud_fd) = (NetnsFd::fake(node), NetnsFd::fake(eud));
    let (own, given) = expected;
    assert_eq!(
        PlacedVeth::new(link, &node_fd, &eud_fd).map(drop),
        Err(Misplaced { own, given })
    );
}

#[rstest]
#[case::node_1s_euds_end(
    EudVeth::new(node_id(1), EudLink::Detached).eud_end(),
    Some(Netns::Eud(node_id(1)))
)]
#[case::node_4s_eud_port(
    EudVeth::new(node_id(4), EudLink::Attached).node_end(),
    Some(Netns::Node(node_id(4)))
)]
#[case::node_4s_euds_end_in_no_namespace_held(
    EudVeth::new(node_id(4), EudLink::Attached).eud_end(),
    None
)]
fn what_goes_in_a_namespace_is_found_in_its_own_among_those_held_or_nowhere(
    #[case] end: VethEnd,
    #[case] expected: Option<Netns>,
) {
    let held: Vec<NetnsFd> = [
        Netns::Node(node_id(1)),
        Netns::Eud(node_id(1)),
        Netns::Node(node_id(4)),
    ]
    .into_iter()
    .map(NetnsFd::fake)
    .collect();
    let found = |end: VethEnd| place_among(&held, end).map(|end| end.netns().netns());
    assert_eq!(found(end), expected);
}

#[test]
fn a_placed_node_gives_its_eud_port_in_its_namespace_down_and_none_without_an_eud() {
    let plan = plan();
    let [one, four] = [&plan.nodes()[0], &plan.nodes()[1]];
    let own_fd = NetnsFd::fake(Netns::Node(node_id(1)));
    let port = own_fd
        .place(one)
        .expect("its own")
        .eud_port()
        .expect("node 1 has an EUD");
    assert_eq!(
        (port.get().name(), port.get().state()),
        (NODE_EUD_PORT, LinkState::Down)
    );
    assert_eq!(port.get().netns(), port.netns().netns());
    let fd4 = NetnsFd::fake(Netns::Node(node_id(4)));
    assert!(fd4.place(four).expect("its own").eud_port().is_none());
}

#[rstest]
#[case::rung(MediumAlarm::ring)]
#[case::dropped(drop)]
#[tokio::test]
async fn a_medium_that_stopped_stays_stopped_however_often_it_is_asked(
    #[case] end: fn(MediumAlarm),
) {
    let (alarm, watch) = MediumWatch::new();
    end(alarm);
    for _ in 0..3 {
        watch.stopped().await;
    }
    assert!(watch.0.is_cancelled(), "the watch stays stopped");
}

#[rstest]
#[case::not_listed(NoChannelMax::NotListed, "the card lists no such channel")]
#[case::disabled(NoChannelMax::Disabled, "the channel is disabled")]
#[case::no_power(NoChannelMax::NoPower, "the channel has no maximum TX power")]
fn a_radio_without_a_card_max_names_its_channel_and_says_why(
    #[case] reason: NoChannelMax,
    #[case] why: &str,
) {
    let error = PortError::NoCardMax {
        radio: Radio::new(node_id(1), skein_common::regulatory::Band::Mesh5),
        frequency: Khz::from_mhz(5660),
        reason,
    };
    assert_eq!(
        error.to_string(),
        "radio skein-1-mesh5 reports no TX power on 5660 MHz"
    );
    assert_eq!(error.kind(), "no-card-max");
    let source = std::error::Error::source(&error).map(ToString::to_string);
    assert_eq!(source.as_deref(), Some(why));
}

#[test]
fn a_file_error_says_what_was_done_with_which_file() {
    let error = PortError::file(
        FileAction::ClearImmutable,
        "/var/lib/nixos-containers/skein-3/var/empty",
        io::Error::from(io::ErrorKind::PermissionDenied),
    );
    assert_eq!(
        error.to_string(),
        "clearing the immutable flag of /var/lib/nixos-containers/skein-3/var/empty"
    );
    assert_eq!(error.kind(), "io");
    // A netlink error is the port's error as it is: its message, and its label.
    let socket = PortError::from(NetlinkError::Socket(
        NetlinkSocket::Generic,
        io::Error::other("no"),
    ));
    assert_eq!(socket.to_string(), "opening a generic netlink socket");
    let generic = PortError::from(NetlinkError::GenericSocket(
        genetlink::GenetlinkError::NoMessageReceived,
    ));
    assert_eq!(generic.to_string(), "opening a generic netlink socket");
    assert_eq!(generic.kind(), "socket");
}

#[test]
fn every_file_action_reads_as_the_errors_name_it() {
    // Every variant, each text from a match without a `_` arm: a new variant does not
    // compile here until its text is pinned.
    for &action in FileAction::VARIANTS {
        let text = match action {
            FileAction::Read => "reading",
            FileAction::Write => "writing",
            FileAction::Create => "creating",
            FileAction::Open => "opening",
            FileAction::Remove => "removing",
            FileAction::List => "listing",
            FileAction::Connect => "connecting to",
            FileAction::Share => "making a shared mount point of",
            FileAction::MountNamespace => "mounting a new network namespace on",
            FileAction::ClearImmutable => "clearing the immutable flag of",
        };
        assert_eq!(action.to_string(), text, "{action:?}");
    }
}
