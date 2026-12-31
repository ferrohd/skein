// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the ports' types: what goes in a namespace placed only in its own, the medium's watch,
//! and the port errors' texts and labels.

use rstest::rstest;
use skein_common::radio::Band;
use skein_common::testing::node_id;
use skein_sim_model::scenario::EudLink;
use skein_systemd::{Job, JobResult};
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
    let error = PortError::from(RadioError::NoCardMax {
        radio: Radio::new(node_id(1), Band::Mesh5),
        frequency: Khz::from_mhz(5660),
        reason,
    });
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
    let error = PortError::from(ContainerError::from(FileError::new(
        FileAction::ClearImmutable,
        "/var/lib/nixos-containers/skein-3/var/empty",
        io::Error::from(io::ErrorKind::PermissionDenied),
    )));
    assert_eq!(
        error.to_string(),
        "clearing the immutable flag of /var/lib/nixos-containers/skein-3/var/empty"
    );
    assert_eq!(error.kind(), "io");
    // A netlink error is the port's error as it is: its message, and its label.
    let socket = PortError::from(RadioError::from(NetlinkError::Socket(
        NetlinkSocket::Generic,
        io::Error::other("no"),
    )));
    assert_eq!(socket.to_string(), "opening a generic netlink socket");
    let generic = PortError::from(RadioError::from(NetlinkError::GenericSocket(
        genetlink::GenetlinkError::NoMessageReceived,
    )));
    assert_eq!(generic.to_string(), "opening a generic netlink socket");
    assert_eq!(generic.kind(), "socket");
}

/// The texts of `error` and of each of its sources, outermost first.
fn chain(error: &dyn std::error::Error) -> Vec<String> {
    std::iter::successors(Some(error), |e| e.source())
        .map(ToString::to_string)
        .collect()
}

#[rstest]
#[case::radios(
    RadioError::NameTaken(Radio::new(node_id(1), Band::Mesh5)).into(),
    &["the name skein-1-mesh5 is taken"],
    "name-taken"
)]
#[case::namespaces(
    NetnsError::from(ThreadError::Start(io::Error::other("no threads left"))).into(),
    &["starting a thread of its own", "no threads left"],
    "thread"
)]
#[case::links(
    LinkError::from(NetlinkError::NoReply).into(),
    &["the kernel did not reply"],
    "no-reply"
)]
#[case::links_in_a_namespace_not_entered(
    LinkError::from(EnterError::Enter {
        netns: OWN,
        source: io::Error::other("not a namespace"),
    })
    .into(),
    &["entering network namespace skein-1", "not a namespace"],
    "enter-namespace"
)]
#[case::medium(
    MediumError::AlreadyRunning(Unit::Wmediumd).into(),
    &["wmediumd.service is already running"],
    "already-running"
)]
#[case::medium_unit(
    MediumError::from(SystemdError::Job {
        job: Job::Start,
        unit: Unit::Wmediumd.into(),
        result: JobResult::Failed,
        unit_result: Some("exit-code".to_owned()),
    })
    .into(),
    &[
        "systemd",
        "starting wmediumd.service: job failed (the service's result: exit-code)",
    ],
    "job-failed"
)]
#[case::container_units(
    ContainerError::from(SystemdError::NoJobResult {
        job: Job::Stop,
        unit: Unit::Container(node_id(3)).into(),
    })
    .into(),
    &["systemd", "stopping container@skein-3.service: no result from systemd"],
    "no-job-result"
)]
#[case::containers(
    ContainerError::from(FileError::new(
        FileAction::Write,
        "/etc/nixos-containers/skein-3.conf",
        io::Error::other("full"),
    ))
    .into(),
    &["writing /etc/nixos-containers/skein-3.conf", "full"],
    "io"
)]
#[case::radar(
    RadarError::from(FileError::new(
        FileAction::Write,
        "/sys/kernel/debug/ieee80211/skein-1-mesh5/hwsim/dfs_simulate_radar",
        io::Error::other("gone"),
    ))
    .into(),
    &[
        "writing /sys/kernel/debug/ieee80211/skein-1-mesh5/hwsim/dfs_simulate_radar",
        "gone",
    ],
    "io"
)]
#[case::misplaced(
    Misplaced { own: OWN, given: EUD }.into(),
    &[
        "the wrong network namespace",
        "what goes in network namespace skein-1 was given skein-1-eud",
    ],
    "misplaced"
)]
fn a_port_error_is_its_familys_as_it_is_its_text_its_sources_and_its_label(
    #[case] error: PortError,
    #[case] texts: &[&str],
    #[case] kind: &str,
) {
    assert_eq!(chain(&error), texts);
    assert_eq!(error.kind(), kind);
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
