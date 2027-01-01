// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of building and removing the testbed, on fake ports.

use nix::errno::Errno;
use proptest::prelude::*;
use rstest::rstest;
use skein_common::radio::Band;
use skein_common::testing::node_id;
use skein_sim_model::scenario::{EudLink, ImageConfig};

use super::*;
use crate::testbed::air::tests::snrs;
use crate::testbed::fakes::{
    Call, CallLog, FAKE_CARD_MAX, FakeLeftoverContainers, FakeLeftoverMedium,
    FakeLeftoverNamespaces, Refused, Rule, logged, logged_from, paused_runtime, ports, run,
};
use crate::testbed::lock::LockError;
use crate::testbed::ports::RadioError;
use skein_netlink::NetlinkError;

fn radio(n: u8, band: Band) -> Radio {
    Radio::new(node_id(n), band)
}

/// Node 1 with an attached EUD, node 4 100 m east without one, both on the ground in the mesh
/// "a": mesh24 on channel 1, mesh5 on 132+136.
fn two_nodes() -> Plan {
    let run = run(
        "[[nodes]]\nid = 4\ntrajectory = { kind = \"static\", pos = [100.0, 0.0], height_m = 1.5 }\n\
         [[nodes]]\nid = 1\ntrajectory = { kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }\n\
         eud = { attached = true }\n",
    );
    Plan::of_run(&run, &ImageConfig::reference())
}

/// The calls that build [`two_nodes`], in order, written from ADR-093's, ADR-096's, ADR-098's and
/// ADR-105's order: the medium with the 4 radios' stations, then per node in ID order, its
/// namespaces, its radios each created, its `card_max` read on its channel and moved in at once,
/// its EUD link; then the 4 directions' links at t = 0 (both bands); then every container's files,
/// then every boot.
fn building_two_nodes() -> Vec<Call> {
    use Call::{
        AddEudLink, AddNamespace, BootContainer, CreateRadio, MoveRadio, PrepareContainer,
        ReadCardMax, SetLinks, StartMedium,
    };
    let (node1, node4) = (Netns::Node(node_id(1)), Netns::Node(node_id(4)));
    let (mesh24, mesh5) = (Khz::from_mhz(2412), Khz::from_mhz(5660));
    vec![
        StartMedium(4),
        AddNamespace(node1),
        AddNamespace(Netns::Eud(node_id(1))),
        CreateRadio(radio(1, Band::Mesh24)),
        ReadCardMax(radio(1, Band::Mesh24), mesh24),
        MoveRadio(radio(1, Band::Mesh24), node1),
        CreateRadio(radio(1, Band::Mesh5)),
        ReadCardMax(radio(1, Band::Mesh5), mesh5),
        MoveRadio(radio(1, Band::Mesh5), node1),
        AddEudLink(node_id(1)),
        AddNamespace(node4),
        CreateRadio(radio(4, Band::Mesh24)),
        ReadCardMax(radio(4, Band::Mesh24), mesh24),
        MoveRadio(radio(4, Band::Mesh24), node4),
        CreateRadio(radio(4, Band::Mesh5)),
        ReadCardMax(radio(4, Band::Mesh5), mesh5),
        MoveRadio(radio(4, Band::Mesh5), node4),
        SetLinks(4),
        PrepareContainer(node_id(1)),
        PrepareContainer(node_id(4)),
        BootContainer(node_id(1)),
        BootContainer(node_id(4)),
    ]
}

/// Runs a future of these tests to completion.
fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("runtime")
        .block_on(future)
}

#[test]
fn up_starts_the_medium_builds_node_after_node_prepares_then_boots_them_and_down_removes_it_all() {
    let log = CallLog::default();
    let mut lock = RunLock::fake();
    let (up, _) = block_on(up(&mut lock, &two_nodes(), ports(&log))).expect("up");
    assert_eq!(log.calls(), building_two_nodes());
    block_on(up.down()).expect("down");
    let removal = &log.calls()[building_two_nodes().len()..];
    assert_eq!(
        removal,
        [
            Call::RemoveContainer(node_id(1)),
            Call::RemoveContainer(node_id(4)),
            Call::DetachNode(Netns::Node(node_id(1))),
            Call::DetachNode(Netns::Node(node_id(4))),
            Call::DestroyRadios,
            Call::DeleteNamespace(Netns::Node(node_id(4))),
            Call::DeleteNamespace(Netns::Eud(node_id(1))),
            Call::DeleteNamespace(Netns::Node(node_id(1))),
            Call::StopMedium,
        ]
    );
}

#[test]
fn the_testbed_keeps_how_long_its_setup_took_and_each_boot_from_the_start_of_the_boots() {
    let log = CallLog::with([
        Rule::lasting(Call::StartMedium(4), Duration::from_secs(2)),
        Rule::lasting(Call::BootContainer(node_id(1)), Duration::from_secs(3)),
        Rule::lasting(Call::BootContainer(node_id(4)), Duration::from_secs(7)),
    ]);
    let mut lock = RunLock::fake();
    let mut result = None;
    let logs = logged_from(tracing::Level::INFO, || {
        result = Some(paused_runtime().block_on(up(&mut lock, &two_nodes(), ports(&log))));
    });
    let Some(Ok((up, _))) = result else {
        panic!("up: {result:?}");
    };
    assert_eq!(
        up.setup(),
        &Setup {
            // The medium's 2 s, then the boots together: the slowest, node 4's 7 s.
            took: Duration::from_secs(9),
            boots: BTreeMap::from([
                (node_id(1), Duration::from_secs(3)),
                (node_id(4), Duration::from_secs(7)),
            ]),
        }
    );
    assert!(
        logs.contains("testbed up nodes=2 took_ms=9000 slowest_boot_ms=7000"),
        "{logs}"
    );
    paused_runtime().block_on(up.down()).expect("down");
}

#[test]
fn a_plan_whose_events_name_a_node_it_lacks_fails_at_placing_them_and_its_testbed_is_removed() {
    // A scenario's events name only its nodes (skein-sim-model's checks): another's stand in.
    let other = run(
        "[[nodes]]\nid = 9\ntrajectory = { kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }\n\
         [[events]]\nat_s = 1\nkind = \"crash\"\nnode = 9\n",
    );
    let plan = two_nodes().with_events(other.events().clone());
    let log = CallLog::default();
    let mut lock = RunLock::fake();
    let mut result = None;
    let logs = logged(|| result = Some(block_on(up(&mut lock, &plan, ports(&log)))));
    let Some(Err(failed)) = result else {
        panic!("the setup places the events");
    };
    assert_eq!(failed.step, Step::PlaceEvents);
    assert_eq!(failed.kind(), "place-events");
    assert!(
        matches!(
            failed.source,
            StepError::NotHeld(NotHeld(netns)) if netns == Netns::Node(node_id(9))
        ),
        "{:?}",
        failed.source
    );
    assert!(failed.rollback.is_empty(), "{:?}", failed.rollback);
    let calls = log.calls();
    let built = building_two_nodes().len();
    assert_eq!(calls[..built], building_two_nodes());
    assert_eq!(
        calls[built..],
        [
            Call::RemoveContainer(node_id(1)),
            Call::RemoveContainer(node_id(4)),
            Call::DetachNode(Netns::Node(node_id(1))),
            Call::DetachNode(Netns::Node(node_id(4))),
            Call::DestroyRadios,
            Call::DeleteNamespace(Netns::Node(node_id(4))),
            Call::DeleteNamespace(Netns::Eud(node_id(1))),
            Call::DeleteNamespace(Netns::Node(node_id(1))),
            Call::StopMedium,
        ]
    );
    assert!(!logs.contains("dropped without being removed"), "{logs}");
}

#[test]
fn a_testbed_is_up_under_the_runs_lock_which_no_second_run_takes_until_it_is_down() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("lock");
    let mut lock = RunLock::acquire(&path).expect("free");
    let (up, _) = block_on(up(&mut lock, &two_nodes(), ports(&CallLog::default()))).expect("up");
    assert!(
        matches!(RunLock::acquire(&path), Err(LockError::Held(_))),
        "a second run while the testbed is up"
    );
    block_on(up.down()).expect("down");
    drop(lock);
    let _next = RunLock::acquire(&path).expect("free once the testbed is down");
}

/// A script is played once: it is not `Clone`, so once [`Up::hold_from`] took it a second hold has
/// none to take (E0382). This does not compile if it is: both impls would apply.
const _: () = {
    trait AmbiguousIfClone<A> {
        const PLAYED_ONCE: () = ();
    }
    impl<T> AmbiguousIfClone<()> for T {}
    impl<T: Clone> AmbiguousIfClone<u8> for T {}
    let () = <Script as AmbiguousIfClone<_>>::PLAYED_ONCE;
};

#[test]
fn the_links_are_set_with_what_each_radios_card_allows() {
    // etsi's formula: 20 dBm EIRP less 5 dBi on mesh24, 15 dBm; 27 less 5 on mesh5, 22 dBm. The
    // fake's card of 20 dBm leaves mesh24 at 15 and holds mesh5 to 20; a card of 5 dBm takes 10 dB
    // off every mesh24 link and 15 dB off every mesh5 one.
    let snrs = |card_max: TxLevel| {
        let fakes = ports(&CallLog::default());
        let medium = fakes.medium.clone();
        let ports = Ports {
            radios: fakes.radios.with_card_max(card_max),
            ..fakes
        };
        let mut lock = RunLock::fake();
        let (up, _) = block_on(up(&mut lock, &two_nodes(), ports)).expect("up");
        block_on(up.down()).expect("down");
        snrs(&medium.updates())
    };
    let (open, tight) = (snrs(FAKE_CARD_MAX), snrs(TxLevel::from_dbm(5)));
    assert_eq!(open.len(), 4);
    let mesh24 = [
        radio(1, Band::Mesh24).address(),
        radio(4, Band::Mesh24).address(),
    ];
    for (a, b) in open.iter().zip(&tight) {
        assert_eq!((a.from, a.to), (b.from, b.to));
        let lower = if mesh24.contains(&a.from) { 10 } else { 15 };
        assert_eq!(a.snr.db() - b.snr.db(), lower, "{a:?} vs {b:?}");
    }
}

/// The calls of a setup of [`two_nodes`] in which `failed` fails, written from the ports'
/// all-or-nothing steps: the steps up to it, and after a failed write the other containers'
/// writes, as every container's files are written; then the removal of exactly what they made:
/// the prepared containers, every node's namespace made detached, the radios, the namespaces made
/// in reverse, the medium. A medium that did not start leaves nothing to remove.
fn failing_setup(failed: Call) -> Vec<Call> {
    let steps = building_two_nodes();
    let at = steps
        .iter()
        .position(|&step| step == failed)
        .expect("a building step");
    let tried = if matches!(failed, Call::PrepareContainer(_)) {
        steps
            .iter()
            .rposition(|step| matches!(step, Call::PrepareContainer(_)))
            .expect("containers")
    } else {
        at
    };
    let mut calls = steps[..=tried].to_vec();
    if failed == Call::StartMedium(4) {
        return calls;
    }
    let made: Vec<Call> = calls.iter().copied().filter(|&c| c != failed).collect();
    calls.extend(made.iter().filter_map(|call| {
        if let Call::PrepareContainer(node) = call {
            Some(Call::RemoveContainer(*node))
        } else {
            None
        }
    }));
    calls.extend(made.iter().filter_map(|call| {
        if let Call::AddNamespace(netns @ Netns::Node(_)) = call {
            Some(Call::DetachNode(*netns))
        } else {
            None
        }
    }));
    calls.push(Call::DestroyRadios);
    calls.extend(made.iter().rev().filter_map(|call| {
        if let Call::AddNamespace(netns) = call {
            Some(Call::DeleteNamespace(*netns))
        } else {
            None
        }
    }));
    calls.push(Call::StopMedium);
    calls
}

/// The step of a building call.
fn step_of(call: Call) -> Step {
    match call {
        Call::StartMedium(_) => Step::StartMedium,
        Call::AddNamespace(netns) => Step::AddNamespace(netns),
        Call::CreateRadio(radio) => Step::CreateRadio(radio),
        Call::ReadCardMax(radio, _) => Step::ReadCardMax(radio),
        Call::MoveRadio(radio, _) => Step::MoveRadio(radio),
        Call::SetLinks(_) => Step::SetLinks,
        Call::AddEudLink(node) => Step::AddEudLink(node),
        Call::PrepareContainer(node) => Step::PrepareContainer(node),
        Call::BootContainer(node) => Step::BootContainer(node),
        Call::DeleteNamespace(_)
        | Call::ListNamespaces
        | Call::DestroyRadios
        | Call::StopMedium
        | Call::CleanMedium
        | Call::RemoveContainer(_)
        | Call::ListContainers
        | Call::SetLinkState(..)
        | Call::SimulateRadar(_)
        | Call::DestroyNodeRadios(_)
        | Call::DetachNode(_)
        | Call::ClearNode(..)
        | Call::ShutDownContainer(_)
        | Call::CrashContainer(_)
        | Call::StartRecording
        | Call::StopRecording
        | Call::StartUnit(_)
        | Call::StopUnit(_)
        | Call::UnitState(_)
        | Call::KillContainer(_)
        | Call::ResetFailed(_) => unreachable!("not a building step: {call:?}"),
    }
}

#[test]
fn a_failure_at_any_step_removes_exactly_what_was_built_before_it() {
    for failing in building_two_nodes() {
        let log = CallLog::with([Rule::fail(failing)]);
        let Err(failed) = block_on(up(&mut RunLock::fake(), &two_nodes(), ports(&log))) else {
            panic!("{failing:?} failed, yet the testbed came up");
        };
        assert_eq!(failed.step, step_of(failing), "{failing:?}");
        assert!(
            failed.rollback.is_empty(),
            "{failing:?}: {:?}",
            failed.rollback
        );
        assert_eq!(log.calls(), failing_setup(failing), "{failing:?}");
    }
}

#[test]
fn a_radio_without_its_card_max_fails_reading_it_and_what_was_built_is_removed() {
    // Node 4's radios are in the link plan, but the plan builds node 1 alone, so no card of node
    // 4's is read: its mesh24 radio is the link plan's first without one.
    let log = CallLog::default();
    let plan = two_nodes().without_node(node_id(4));
    let Err(failed) = block_on(up(&mut RunLock::fake(), &plan, ports(&log))) else {
        panic!("came up without node 4's cards");
    };
    assert_eq!(failed.step, Step::ReadCardMax(radio(4, Band::Mesh24)));
    assert_eq!(failed.kind(), "read-card-max");
    let missing = CardMaxMissing {
        node: node_id(4),
        band: Band::Mesh24,
        frequency: Khz::from_mhz(2412),
    };
    assert!(
        matches!(failed.source, StepError::CardMaxMissing(reason) if reason == missing),
        "{:?}",
        failed.source
    );
    assert!(failed.rollback.is_empty(), "{:?}", failed.rollback);
    // Node 1 is built, then removed: no link is set, no container written.
    let node1 = Netns::Node(node_id(1));
    let building = building_two_nodes();
    let node4 = building
        .iter()
        .position(|&c| c == Call::AddNamespace(Netns::Node(node_id(4))))
        .expect("node 4's namespace");
    let expected: Vec<Call> = [Call::StartMedium(2)]
        .into_iter()
        .chain(building[1..node4].iter().copied())
        .chain([
            Call::DetachNode(node1),
            Call::DestroyRadios,
            Call::DeleteNamespace(Netns::Eud(node_id(1))),
            Call::DeleteNamespace(node1),
            Call::StopMedium,
        ])
        .collect();
    assert_eq!(log.calls(), expected);
}

#[test]
fn a_medium_that_refused_to_start_is_neither_stopped_nor_followed_by_anything() {
    let log = CallLog::with([Rule::fail(Call::StartMedium(4))]);
    let Err(failed) = block_on(up(&mut RunLock::fake(), &two_nodes(), ports(&log))) else {
        panic!("came up without a medium");
    };
    assert_eq!(failed.kind(), "start-medium");
    assert_eq!(log.calls(), [Call::StartMedium(4)]);
}

#[rstest]
#[case::node_1s_write(
    vec![Call::PrepareContainer(node_id(1))],
    Step::PrepareContainer(node_id(1)),
    vec![node_id(4)]
)]
#[case::node_4s_write(
    vec![Call::PrepareContainer(node_id(4))],
    Step::PrepareContainer(node_id(4)),
    vec![node_id(1)]
)]
#[case::both_writes(
    vec![Call::PrepareContainer(node_id(1)), Call::PrepareContainer(node_id(4))],
    Step::PrepareContainer(node_id(1)),
    vec![]
)]
#[case::node_1s_boot(
    vec![Call::BootContainer(node_id(1))],
    Step::BootContainer(node_id(1)),
    vec![node_id(1), node_id(4)]
)]
#[case::node_4s_boot(
    vec![Call::BootContainer(node_id(4))],
    Step::BootContainer(node_id(4)),
    vec![node_id(1), node_id(4)]
)]
fn a_failed_write_or_boot_removes_exactly_the_prepared_containers(
    #[case] failing: Vec<Call>,
    #[case] step: Step,
    #[case] removed: Vec<NodeId>,
) {
    let log = CallLog::with(failing.iter().copied().map(Rule::fail));
    let Err(failed) = block_on(up(&mut RunLock::fake(), &two_nodes(), ports(&log))) else {
        panic!("came up");
    };
    assert_eq!(failed.step, step);
    let calls = log.calls();
    let removals: Vec<NodeId> = calls
        .iter()
        .filter_map(|c| {
            if let Call::RemoveContainer(node) = c {
                Some(*node)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(removals, removed);
    let boots = calls.iter().any(|c| matches!(c, Call::BootContainer(_)));
    let prepared_all = !failing
        .iter()
        .any(|c| matches!(c, Call::PrepareContainer(_)));
    assert_eq!(boots, prepared_all, "boots only once all is written");
}

#[test]
fn every_containers_files_are_written_before_a_failed_write_ends_the_setup() {
    // Node 1's files fail at once; node 4's take a while, and are waited for, then removed.
    let log = CallLog::with([
        Rule::fail(Call::PrepareContainer(node_id(1))),
        Rule::slow(Call::PrepareContainer(node_id(4))),
    ]);
    let Err(failed) = block_on(up(&mut RunLock::fake(), &two_nodes(), ports(&log))) else {
        panic!("came up");
    };
    assert_eq!(failed.step, Step::PrepareContainer(node_id(1)));
    let calls = log.calls();
    let built = building_two_nodes()
        .iter()
        .position(|&c| c == Call::PrepareContainer(node_id(1)))
        .expect("prepared");
    assert_eq!(
        calls[built..built.saturating_add(3)],
        [
            Call::PrepareContainer(node_id(1)),
            Call::PrepareContainer(node_id(4)),
            Call::RemoveContainer(node_id(4)),
        ]
    );
    assert!(!calls.iter().any(|c| matches!(c, Call::BootContainer(_))));
}

#[test]
fn a_boot_given_up_when_another_fails_is_removed_with_its_container() {
    // Node 1's boot never ends; node 4's fails, which ends the wait for node 1's.
    let log = CallLog::with([
        Rule::fail(Call::BootContainer(node_id(4))),
        Rule::pending(Call::BootContainer(node_id(1))),
    ]);
    let Err(failed) = block_on(up(&mut RunLock::fake(), &two_nodes(), ports(&log))) else {
        panic!("came up");
    };
    assert_eq!(failed.step, Step::BootContainer(node_id(4)));
    let calls = log.calls();
    let booting = building_two_nodes()
        .iter()
        .position(|&c| c == Call::BootContainer(node_id(1)))
        .expect("booted");
    assert_eq!(
        calls[booting..],
        [
            Call::BootContainer(node_id(1)),
            Call::BootContainer(node_id(4)),
            Call::RemoveContainer(node_id(1)),
            Call::RemoveContainer(node_id(4)),
            Call::DetachNode(Netns::Node(node_id(1))),
            Call::DetachNode(Netns::Node(node_id(4))),
            Call::DestroyRadios,
            Call::DeleteNamespace(Netns::Node(node_id(4))),
            Call::DeleteNamespace(Netns::Eud(node_id(1))),
            Call::DeleteNamespace(Netns::Node(node_id(1))),
            Call::StopMedium,
        ]
    );
}

#[test]
fn a_rollback_that_fails_is_reported_with_the_failure_it_undoes() {
    let log = CallLog::with([
        Rule::fail(Call::CreateRadio(radio(4, Band::Mesh5))),
        Rule::fail(Call::DeleteNamespace(Netns::Eud(node_id(1)))),
    ]);
    let Err(failed) = block_on(up(&mut RunLock::fake(), &two_nodes(), ports(&log))) else {
        panic!("came up");
    };
    assert_eq!(failed.step, Step::CreateRadio(radio(4, Band::Mesh5)));
    let rollback: Vec<Removal> = failed.rollback.iter().map(|f| f.step).collect();
    assert_eq!(rollback, [Removal::Namespace(Netns::Eud(node_id(1)))]);
    // The namespaces after the one that failed were removed all the same, then the medium stopped.
    let calls = log.calls();
    assert_eq!(
        calls[calls.len().saturating_sub(2)..],
        [
            Call::DeleteNamespace(Netns::Node(node_id(1))),
            Call::StopMedium
        ]
    );
}

#[rstest]
#[case::a_containers(vec![Call::RemoveContainer(node_id(4))])]
#[case::a_nodes_detach(vec![Call::DetachNode(Netns::Node(node_id(4)))])]
#[case::the_radios(vec![Call::DestroyRadios])]
#[case::a_namespaces(vec![Call::DeleteNamespace(Netns::Node(node_id(4)))])]
#[case::the_mediums(vec![Call::StopMedium])]
#[case::one_of_each(vec![
    Call::RemoveContainer(node_id(1)),
    Call::DetachNode(Netns::Node(node_id(1))),
    Call::DestroyRadios,
    Call::DeleteNamespace(Netns::Node(node_id(1))),
    Call::StopMedium,
])]
fn removal_goes_on_past_steps_that_fail_and_reports_each(#[case] failing: Vec<Call>) {
    let log = CallLog::with(failing.iter().copied().map(Rule::fail));
    let mut lock = RunLock::fake();
    let (up, _) = block_on(up(&mut lock, &two_nodes(), ports(&log))).expect("up");
    let Err(TeardownFailed(failures)) = block_on(up.down()) else {
        panic!("removal succeeded");
    };
    let reported: Vec<Removal> = failures.iter().map(|f| f.step).collect();
    let expected: Vec<Removal> = failing
        .iter()
        .map(|call| match call {
            Call::RemoveContainer(node) => Removal::Container(*node),
            Call::DetachNode(Netns::Node(node)) => Removal::Detach(*node),
            Call::DestroyRadios => Removal::Radios,
            Call::DeleteNamespace(netns) => Removal::Namespace(*netns),
            Call::StopMedium => Removal::Medium,
            other @ (Call::AddNamespace(_)
            | Call::ListNamespaces
            | Call::CreateRadio(_)
            | Call::ReadCardMax(..)
            | Call::MoveRadio(..)
            | Call::SetLinks(_)
            | Call::AddEudLink(_)
            | Call::StartMedium(_)
            | Call::CleanMedium
            | Call::PrepareContainer(_)
            | Call::BootContainer(_)
            | Call::ListContainers
            | Call::SetLinkState(..)
            | Call::SimulateRadar(_)
            | Call::DestroyNodeRadios(_)
            | Call::DetachNode(Netns::Eud(_))
            | Call::ClearNode(..)
            | Call::ShutDownContainer(_)
            | Call::CrashContainer(_)
            | Call::StartRecording
            | Call::StopRecording
            | Call::StartUnit(_)
            | Call::StopUnit(_)
            | Call::UnitState(_)
            | Call::KillContainer(_)
            | Call::ResetFailed(_)) => unreachable!("{other:?}"),
        })
        .collect();
    assert_eq!(reported, expected);
    let removal = &log.calls()[building_two_nodes().len()..];
    assert_eq!(removal.len(), 9, "every step tried: {removal:?}");
}

#[rstest]
// One value of each variant; the text comes from a match without a `_` arm, so a new variant does
// not compile here until its text is pinned.
#[case::start_medium(Step::StartMedium)]
#[case::add_namespace(Step::AddNamespace(Netns::Eud(node_id(1))))]
#[case::create_radio(Step::CreateRadio(radio(4, Band::Mesh5)))]
#[case::read_card_max(Step::ReadCardMax(radio(4, Band::Mesh5)))]
#[case::move_radio(Step::MoveRadio(radio(4, Band::Mesh5)))]
#[case::add_eud_link(Step::AddEudLink(node_id(1)))]
#[case::set_links(Step::SetLinks)]
#[case::prepare_container(Step::PrepareContainer(node_id(4)))]
#[case::boot_container(Step::BootContainer(node_id(4)))]
#[case::place_node(Step::PlaceNode(node_id(4)))]
#[case::place_events(Step::PlaceEvents)]
fn every_step_says_what_it_does_and_what_it_acts_on(#[case] step: Step) {
    let text = match step {
        Step::StartMedium => "starting the medium (wmediumd)",
        Step::AddNamespace(_) => "creating network namespace skein-1-eud",
        Step::CreateRadio(_) => "creating radio skein-4-mesh5",
        Step::ReadCardMax(_) => "reading the card_max of radio skein-4-mesh5",
        Step::MoveRadio(_) => "moving radio skein-4-mesh5 into skein-4",
        Step::AddEudLink(_) => "creating the EUD link of node 1",
        Step::SetLinks => "setting every link's SNR in the medium",
        Step::PrepareContainer(_) => "writing the files of the container of node 4",
        Step::BootContainer(_) => "booting the container of node 4",
        Step::PlaceNode(_) => "placing node 4 in its namespaces",
        Step::PlaceEvents => "placing the run's events on the testbed's nodes",
    };
    assert_eq!(step.to_string(), text);
}

#[rstest]
// One value of each variant; the text comes from a match without a `_` arm, so a new variant does
// not compile here until its text is pinned.
#[case::container(Removal::Container(node_id(4)))]
#[case::detach(Removal::Detach(node_id(4)))]
#[case::radios(Removal::Radios)]
#[case::namespace(Removal::Namespace(Netns::Eud(node_id(1))))]
#[case::medium(Removal::Medium)]
fn every_removal_says_what_it_does_and_what_it_acts_on(#[case] removal: Removal) {
    let text = match removal {
        Removal::Container(_) => "removing the container of node 4",
        Removal::Detach(_) => "taking node 4's interfaces out of their masters",
        Removal::Radios => "destroying the radios",
        Removal::Namespace(_) => "removing network namespace skein-1-eud",
        Removal::Medium => "stopping the medium (wmediumd)",
    };
    assert_eq!(removal.to_string(), text);
}

/// A port's refusal.
fn refused() -> PortError {
    RadioError::Netlink(NetlinkError::Refused(Errno::EIO)).into()
}

#[rstest]
#[case::container(Removal::Container(node_id(1)), "remove-container")]
#[case::detach(Removal::Detach(node_id(1)), "detach-node")]
#[case::radios(Removal::Radios, "destroy-radios")]
#[case::namespace(Removal::Namespace(Netns::Eud(node_id(1))), "remove-namespace")]
#[case::medium(Removal::Medium, "stop-medium")]
fn a_failed_step_is_labelled_by_what_it_did(#[case] step: Removal, #[case] kind: &str) {
    let failed = RemovalFailed {
        step,
        source: refused(),
    };
    assert_eq!(failed.kind(), kind);
}

#[test]
fn a_teardown_or_a_clean_is_labelled_by_its_first_failure() {
    let teardown = TeardownFailed(NonEmpty::from_vec_push(
        vec![RemovalFailed {
            step: Removal::Radios,
            source: refused(),
        }],
        RemovalFailed {
            step: Removal::Medium,
            source: refused(),
        },
    ));
    assert_eq!(teardown.kind(), "destroy-radios");
    assert_eq!(
        CleanFailed::ListNamespaces(Refused.into()).kind(),
        "list-namespaces"
    );
    assert_eq!(CleanFailed::Remove(teardown.0).kind(), "destroy-radios");
}

#[test]
fn a_testbed_dropped_without_being_removed_says_so_and_one_removed_does_not() {
    let mut lock = RunLock::fake();
    let (dropped, _) =
        block_on(up(&mut lock, &two_nodes(), ports(&CallLog::default()))).expect("up");
    let log = logged(|| drop(dropped));
    assert!(log.contains("dropped without being removed"), "{log}");

    let (removed, _) =
        block_on(up(&mut lock, &two_nodes(), ports(&CallLog::default()))).expect("up");
    let log = logged(|| block_on(removed.down()).expect("down"));
    assert_eq!(log, "");
}

/// The containers [`clean_with`] finds left.
fn leftover_containers() -> Vec<NodeId> {
    vec![node_id(3), node_id(9)]
}

/// The namespaces [`clean_with`] finds left.
fn leftover_namespaces() -> Vec<Netns> {
    vec![
        Netns::Node(node_id(3)),
        Netns::Eud(node_id(3)),
        Netns::Node(node_id(9)),
    ]
}

/// The calls of [`clean_with`]: both listed first, then the containers removed before the
/// namespaces they run in.
fn removing() -> Vec<Call> {
    [Call::ListContainers, Call::ListNamespaces]
        .into_iter()
        .chain(
            leftover_containers()
                .iter()
                .map(|&n| Call::RemoveContainer(n)),
        )
        .chain(
            leftover_namespaces()
                .iter()
                .map(|&n| Call::DeleteNamespace(n)),
        )
        .chain([Call::CleanMedium])
        .collect()
}

/// A clean of the leftover containers and namespaces, and of `medium_left`, on fakes whose calls
/// go into `log`.
fn clean_with(log: &CallLog, medium_left: MediumLeftover) -> Result<Leftovers, CleanFailed> {
    let containers = FakeLeftoverContainers::new(log, leftover_containers());
    let mut namespaces = FakeLeftoverNamespaces::new(log, leftover_namespaces());
    let mut medium = FakeLeftoverMedium::new(log, medium_left);
    block_on(clean(
        &mut RunLock::fake(),
        &containers,
        &mut namespaces,
        &mut medium,
    ))
}

#[rstest]
#[case::nothing(MediumLeftover::Nothing)]
#[case::running(MediumLeftover::Running)]
#[case::configuration(MediumLeftover::Configuration)]
fn clean_removes_every_leftover_it_finds(#[case] medium_left: MediumLeftover) {
    let log = CallLog::default();
    let found = clean_with(&log, medium_left).expect("clean");
    assert_eq!(
        found,
        Leftovers {
            containers: leftover_containers(),
            namespaces: leftover_namespaces(),
            medium: medium_left,
        }
    );
    assert_eq!(log.calls(), removing());
}

#[rstest]
#[case::a_container(Call::RemoveContainer(node_id(9)), Removal::Container(node_id(9)))]
#[case::a_namespace(
    Call::DeleteNamespace(Netns::Eud(node_id(3))),
    Removal::Namespace(Netns::Eud(node_id(3)))
)]
#[case::the_medium(Call::CleanMedium, Removal::Medium)]
fn clean_reports_a_leftover_it_cannot_remove_and_removes_the_others(
    #[case] failing: Call,
    #[case] expected: Removal,
) {
    let log = CallLog::with([Rule::fail(failing)]);
    let Err(CleanFailed::Remove(failures)) = clean_with(&log, MediumLeftover::Running) else {
        panic!("clean succeeded");
    };
    assert_eq!(failures.first().step, expected);
    assert_eq!(failures.len(), 1);
    assert_eq!(log.calls(), removing(), "the others still removed");
}

#[rstest]
#[case::containers(Call::ListContainers, 1)]
#[case::namespaces(Call::ListNamespaces, 2)]
fn clean_reports_leftovers_it_cannot_list_and_removes_nothing(
    #[case] failing: Call,
    #[case] listed: usize,
) {
    let log = CallLog::with([Rule::fail(failing)]);
    let failed = clean_with(&log, MediumLeftover::Running);
    assert!(
        matches!(
            (&failed, failing),
            (Err(CleanFailed::ListContainers(_)), Call::ListContainers)
                | (Err(CleanFailed::ListNamespaces(_)), Call::ListNamespaces)
        ),
        "{failed:?}"
    );
    assert_eq!(log.calls(), removing()[..listed], "nothing removed");
}

/// Plans of up to 6 nodes among the first 20 IDs, each with no EUD, an attached or a detached one.
fn plans() -> impl Strategy<Value = Plan> {
    let eud = prop_oneof![
        Just(None),
        Just(Some(EudLink::Attached)),
        Just(Some(EudLink::Detached))
    ];
    prop::collection::btree_map(1..=20_u8, eud, 1..=6)
        .prop_map(|nodes| Plan::of_nodes(nodes.into_iter().map(|(n, eud)| (node_id(n), eud))))
}

/// The values of the calls `made` picks, sorted.
fn sorted<T: Ord>(calls: &[Call], made: impl Fn(Call) -> Option<T>) -> Vec<T> {
    let mut picked: Vec<T> = calls.iter().copied().filter_map(made).collect();
    picked.sort_unstable();
    picked
}

proptest! {
    #[test]
    fn whatever_step_fails_every_entry_of_the_ledger_is_undone_and_nothing_else(
        plan in plans(),
        pick in any::<prop::sample::Index>(),
    ) {
        let built = CallLog::default();
        let mut lock = RunLock::fake();
        let (testbed, _) = block_on(up(&mut lock, &plan, ports(&built))).expect("up");
        let steps = built.calls();
        block_on(testbed.down()).expect("down");
        let failing = steps[pick.index(steps.len())];

        let log = CallLog::with([Rule::fail(failing)]);
        prop_assert!(block_on(up(&mut RunLock::fake(), &plan, ports(&log))).is_err());
        let calls = log.calls();
        let made: Vec<Call> = calls.iter().copied().filter(|&c| c != failing).collect();
        prop_assert_eq!(
            sorted(&made, |c| if let Call::AddNamespace(n) = c { Some(n) } else { None }),
            sorted(&calls, |c| if let Call::DeleteNamespace(n) = c { Some(n) } else { None }),
            "every namespace made is removed, and only those"
        );
        prop_assert_eq!(
            sorted(&made, |c| if let Call::PrepareContainer(n) = c { Some(n) } else { None }),
            sorted(&calls, |c| if let Call::RemoveContainer(n) = c { Some(n) } else { None }),
            "every container prepared is removed, and only those"
        );
        let node_made = |c| {
            if let Call::AddNamespace(n @ Netns::Node(_)) = c { Some(n) } else { None }
        };
        prop_assert_eq!(
            sorted(&made, node_made),
            sorted(&calls, |c| if let Call::DetachNode(n) = c { Some(n) } else { None }),
            "every node's namespace made is detached, and only those"
        );
        let started = failing != Call::StartMedium(plan.nodes().len().saturating_mul(2));
        prop_assert_eq!(calls.contains(&Call::StopMedium), started, "the medium, if it started");
        prop_assert_eq!(calls.contains(&Call::DestroyRadios), started, "the radios");
    }
}
