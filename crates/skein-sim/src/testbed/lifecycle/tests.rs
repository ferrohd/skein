// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of building and removing the testbed, on fake ports.

use std::collections::BTreeSet;

use proptest::prelude::*;
use skein_common::regulatory::Band;

use super::*;
use crate::scenario::EudLink;
use crate::testbed::fakes::{Call, FakeContainers, FakeMedium, FakeNamespaces, Recorder, ports};

fn id(n: u8) -> NodeId {
    NodeId::new(n).expect("test node ID")
}

fn radio(n: u8, band: Band) -> Radio {
    Radio::new(id(n), band)
}

/// Node 1 with an attached EUD, node 4 without one.
fn two_nodes() -> Plan {
    Plan::of_nodes([(id(4), None), (id(1), Some(EudLink::Attached))])
}

/// The calls that build [`two_nodes`], in order, written from ADR-093's, ADR-096's and ADR-098's
/// order: the medium with the 4 radios' stations, then per node in ID order, its namespaces, its
/// radios each moved in at once, its EUD link; then the containers.
fn building_two_nodes() -> Vec<Call> {
    use Call::{AddEudLink, AddNamespace, CreateRadio, MoveRadio, StartContainer, StartMedium};
    let (node1, node4) = (Netns::Node(id(1)), Netns::Node(id(4)));
    vec![
        StartMedium(4),
        AddNamespace(node1),
        AddNamespace(Netns::Eud(id(1))),
        CreateRadio(radio(1, Band::Mesh24)),
        MoveRadio(radio(1, Band::Mesh24), node1),
        CreateRadio(radio(1, Band::Mesh5)),
        MoveRadio(radio(1, Band::Mesh5), node1),
        AddEudLink(id(1)),
        AddNamespace(node4),
        CreateRadio(radio(4, Band::Mesh24)),
        MoveRadio(radio(4, Band::Mesh24), node4),
        CreateRadio(radio(4, Band::Mesh5)),
        MoveRadio(radio(4, Band::Mesh5), node4),
        StartContainer(id(1)),
        StartContainer(id(4)),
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
fn up_starts_the_medium_builds_node_after_node_boots_them_and_down_removes_it_all_in_reverse() {
    let recorder = Recorder::default();
    let up = block_on(up(&two_nodes(), ports(&recorder))).expect("up");
    assert_eq!(recorder.calls(), building_two_nodes());
    block_on(up.down()).expect("down");
    let removal = &recorder.calls()[building_two_nodes().len()..];
    assert_eq!(
        removal,
        [
            Call::RemoveContainer(id(1)),
            Call::RemoveContainer(id(4)),
            Call::DestroyRadios,
            Call::DeleteNamespace(Netns::Node(id(4))),
            Call::DeleteNamespace(Netns::Eud(id(1))),
            Call::DeleteNamespace(Netns::Node(id(1))),
            Call::StopMedium,
        ]
    );
}

/// What removing the testbed after `built` calls must do: remove every container if any was asked
/// to start, since they start together; destroy the radios, then remove the namespaces made in
/// reverse, then stop the medium. A namespace whose creation failed was not made; a medium whose
/// start failed is stopped all the same, in case it started half way.
fn undoing(built: &[Call], failed: Call) -> Vec<Call> {
    let started = built.iter().any(|c| matches!(c, Call::StartContainer(_)));
    let containers = building_two_nodes()
        .into_iter()
        .filter(|_| started)
        .filter_map(|call| {
            if let Call::StartContainer(node) = call {
                Some(Call::RemoveContainer(node))
            } else {
                None
            }
        });
    let made = built
        .iter()
        .filter(|&&call| call != failed)
        .filter_map(|call| {
            if let Call::AddNamespace(netns) = call {
                Some(Call::DeleteNamespace(*netns))
            } else {
                None
            }
        });
    let mut namespaces: Vec<Call> = made.collect();
    namespaces.reverse();
    containers
        .chain([Call::DestroyRadios])
        .chain(namespaces)
        .chain([Call::StopMedium])
        .collect()
}

#[test]
fn a_failure_at_any_step_removes_exactly_what_was_built_before_it() {
    let steps = building_two_nodes();
    for (k, &failing) in steps.iter().enumerate() {
        let recorder = Recorder::failing([failing]);
        let Err(failed) = block_on(up(&two_nodes(), ports(&recorder))) else {
            panic!("step {k} ({failing:?}) failed, yet the testbed came up");
        };
        let expected_step = match failing {
            Call::StartMedium(_) => Step::StartMedium,
            Call::AddNamespace(netns) => Step::AddNamespace(netns),
            Call::CreateRadio(radio) => Step::CreateRadio(radio),
            Call::MoveRadio(radio, _) => Step::MoveRadio(radio),
            Call::AddEudLink(node) => Step::AddEudLink(node),
            Call::StartContainer(node) => Step::StartContainer(node),
            Call::DeleteNamespace(_)
            | Call::ListNamespaces
            | Call::DestroyRadios
            | Call::StopMedium
            | Call::CleanMedium
            | Call::RemoveContainer(_)
            | Call::ListContainers => unreachable!("not a building step"),
        };
        assert_eq!(failed.step, expected_step, "step {k}");
        assert!(
            failed.rollback.is_empty(),
            "step {k}: {:?}",
            failed.rollback
        );
        let calls = recorder.calls();
        assert_eq!(
            calls[..=k],
            steps[..=k],
            "step {k}: built up to the failure"
        );
        assert_eq!(
            calls[k + 1..],
            undoing(&steps[..=k], failing),
            "step {k}: then undone"
        );
    }
}

#[test]
fn a_rollback_that_fails_is_reported_with_the_failure_it_undoes() {
    let recorder = Recorder::failing([
        Call::CreateRadio(radio(4, Band::Mesh5)),
        Call::DeleteNamespace(Netns::Eud(id(1))),
    ]);
    let Err(failed) = block_on(up(&two_nodes(), ports(&recorder))) else {
        panic!("came up");
    };
    assert_eq!(failed.step, Step::CreateRadio(radio(4, Band::Mesh5)));
    let rollback: Vec<Removal> = failed.rollback.iter().map(|f| f.step).collect();
    assert_eq!(rollback, [Removal::Namespace(Netns::Eud(id(1)))]);
    // The namespaces after the one that failed were removed all the same, then the medium stopped.
    let calls = recorder.calls();
    assert_eq!(
        calls[calls.len().saturating_sub(2)..],
        [Call::DeleteNamespace(Netns::Node(id(1))), Call::StopMedium]
    );
}

#[test]
fn removal_goes_on_past_steps_that_fail_and_reports_each() {
    for failing in [
        vec![Call::RemoveContainer(id(4))],
        vec![Call::DestroyRadios],
        vec![Call::DeleteNamespace(Netns::Node(id(4)))],
        vec![Call::StopMedium],
        vec![
            Call::RemoveContainer(id(1)),
            Call::DestroyRadios,
            Call::DeleteNamespace(Netns::Node(id(1))),
            Call::StopMedium,
        ],
    ] {
        let recorder = Recorder::failing(failing.clone());
        let up = block_on(up(&two_nodes(), ports(&recorder))).expect("up");
        let Err(TeardownFailed(failures)) = block_on(up.down()) else {
            panic!("{failing:?}: removal succeeded");
        };
        let reported: Vec<Removal> = failures.iter().map(|f| f.step).collect();
        let expected: Vec<Removal> = failing
            .iter()
            .map(|call| match call {
                Call::RemoveContainer(node) => Removal::Container(*node),
                Call::DestroyRadios => Removal::Radios,
                Call::DeleteNamespace(netns) => Removal::Namespace(*netns),
                Call::StopMedium => Removal::Medium,
                other @ (Call::AddNamespace(_)
                | Call::ListNamespaces
                | Call::CreateRadio(_)
                | Call::MoveRadio(..)
                | Call::AddEudLink(_)
                | Call::StartMedium(_)
                | Call::CleanMedium
                | Call::StartContainer(_)
                | Call::ListContainers) => unreachable!("{other:?}"),
            })
            .collect();
        assert_eq!(reported, expected, "{failing:?}");
        let removal = &recorder.calls()[building_two_nodes().len()..];
        assert_eq!(
            removal.len(),
            7,
            "{failing:?}: every step tried: {removal:?}"
        );
    }
}

#[test]
fn clean_removes_every_leftover_it_finds_and_reports_those_it_cannot() {
    let containers = vec![id(3), id(9)];
    let leftovers = vec![Netns::Node(id(3)), Netns::Eud(id(3)), Netns::Node(id(9))];
    // Both listed first, then the containers removed before the namespaces they run in.
    let removing: Vec<Call> = [Call::ListContainers, Call::ListNamespaces]
        .into_iter()
        .chain(containers.iter().map(|&n| Call::RemoveContainer(n)))
        .chain(leftovers.iter().map(|&n| Call::DeleteNamespace(n)))
        .chain([Call::CleanMedium])
        .collect();
    let clean_with = |recorder: &Recorder, medium_left: bool| {
        let containers = FakeContainers::new(recorder, containers.clone());
        let mut namespaces = FakeNamespaces::new(recorder, leftovers.clone());
        let mut medium = FakeMedium::new(recorder, medium_left);
        block_on(clean(&containers, &mut namespaces, &mut medium))
    };
    for medium_left in [false, true] {
        let recorder = Recorder::default();
        let found = clean_with(&recorder, medium_left).expect("clean");
        assert_eq!(
            found,
            Leftovers {
                containers: containers.clone(),
                namespaces: leftovers.clone(),
                medium: medium_left,
            }
        );
        assert_eq!(recorder.calls(), removing, "medium left: {medium_left}");
    }

    for (failing, expected) in [
        (Call::RemoveContainer(id(9)), Removal::Container(id(9))),
        (
            Call::DeleteNamespace(Netns::Eud(id(3))),
            Removal::Namespace(Netns::Eud(id(3))),
        ),
        (Call::CleanMedium, Removal::Medium),
    ] {
        let recorder = Recorder::failing([failing]);
        let Err(CleanFailed::Remove(failures)) = clean_with(&recorder, true) else {
            panic!("{failing:?}: clean succeeded");
        };
        assert_eq!(failures.first().step, expected);
        assert_eq!(failures.len(), 1);
        assert_eq!(
            recorder.calls(),
            removing,
            "{failing:?}: the others still removed"
        );
    }

    for (failing, listed) in [(Call::ListContainers, 1), (Call::ListNamespaces, 2)] {
        let recorder = Recorder::failing([failing]);
        let failed = clean_with(&recorder, true);
        assert!(
            matches!(
                (&failed, failing),
                (Err(CleanFailed::ListContainers(_)), Call::ListContainers)
                    | (Err(CleanFailed::ListNamespaces(_)), Call::ListNamespaces)
            ),
            "{failing:?}: {failed:?}"
        );
        assert_eq!(
            recorder.calls(),
            removing[..listed],
            "{failing:?}: nothing removed"
        );
    }
}

/// Plans of up to 6 nodes among the first 20 IDs, each with no EUD, an attached or a detached one.
fn plans() -> impl Strategy<Value = Plan> {
    let eud = prop_oneof![
        Just(None),
        Just(Some(EudLink::Attached)),
        Just(Some(EudLink::Detached))
    ];
    prop::collection::btree_map(1..=20_u8, eud, 1..=6)
        .prop_map(|nodes| Plan::of_nodes(nodes.into_iter().map(|(n, eud)| (id(n), eud))))
}

proptest! {
    #[test]
    fn whatever_step_fails_nothing_built_is_left(plan in plans(), pick in any::<prop::sample::Index>()) {
        let built = Recorder::default();
        let testbed = block_on(up(&plan, ports(&built))).expect("up");
        let steps = built.calls();
        block_on(testbed.down()).expect("down");
        let failing = steps[pick.index(steps.len())];

        let recorder = Recorder::failing([failing]);
        prop_assert!(block_on(up(&plan, ports(&recorder))).is_err());
        let calls = recorder.calls();
        let mut added: Vec<Netns> = calls
            .iter()
            .filter(|&&c| c != failing)
            .filter_map(|c| if let Call::AddNamespace(n) = c { Some(*n) } else { None })
            .collect();
        let mut deleted: Vec<Netns> = calls
            .iter()
            .filter_map(|c| if let Call::DeleteNamespace(n) = c { Some(*n) } else { None })
            .collect();
        added.sort_unstable();
        deleted.sort_unstable();
        prop_assert_eq!(added, deleted, "every namespace made is removed, and only those");
        prop_assert!(calls.contains(&Call::DestroyRadios), "radios left");
        let removed: BTreeSet<NodeId> = calls
            .iter()
            .filter_map(|c| if let Call::RemoveContainer(n) = c { Some(*n) } else { None })
            .collect();
        let expected: BTreeSet<NodeId> = if calls.iter().any(|c| matches!(c, Call::StartContainer(_))) {
            plan.nodes().iter().map(NodeBed::id).collect()
        } else {
            BTreeSet::new()
        };
        prop_assert_eq!(removed, expected, "every container is removed once one was started");
    }
}
