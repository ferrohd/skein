// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the plan, on desired states the validator builds from skein-common's fixtures (the
//! Nix output, `checks.rust-fixtures`): node 7 of the mesh `alpha`, whose default 5 dBi antennas
//! give 15 dBm on `mesh24` (20 dBm EIRP) and 22 dBm on `mesh5` (27 dBm EIRP, 05 §2.3).

use insta::assert_snapshot;
use rstest::rstest;
use skein_common::config::{DownReason, MissingItem};
use skein_common::regulatory::{Band, Mounting};
use skein_common::tx_power::TxLevel;

use super::*;
use crate::testing::{self, GROUND, OTHER_PASSPHRASE, PASSPHRASE, UAS, UNSET};

/// The plan of `desired` over what the core knows.
fn plan_of(desired: &Desired, observed: &Observed) -> Plan {
    plan(desired, observed, testing::start())
}

/// What a band's steps say, a line each: its actions, or why it has none.
fn lines<P>(steps: &BandSteps<P>) -> Vec<String> {
    match steps {
        BandSteps::Settled(settled) => vec![format!("nothing to do: {settled}")],
        BandSteps::Act(actions) => actions.iter().map(ToString::to_string).collect(),
    }
}

/// What each band's steps say.
fn both_lines(plan: &Plan) -> (Vec<String>, Vec<String>) {
    (lines(plan.mesh24()), lines(plan.mesh5()))
}

/// What radiod applied once it ran `node_toml`'s plan from its start, with [`PASSPHRASE`].
fn applied(node_toml: &str) -> Observed {
    testing::applied(&testing::desired(node_toml))
}

/// What the core knows after radiod applied `node_toml` and the shell read these of each band.
fn applied_and_read(node_toml: &str, mesh24: Readings, mesh5: Readings) -> Observed {
    let mut observed = applied(node_toml);
    observed.read(PerBand::new(mesh24, mesh5));
    observed
}

/// A band whose steps are none: it runs as desired.
const RUNS: &[&str] = &["nothing to do: runs"];

/// The steps of the test node's `mesh5` when radiod has applied nothing to it.
const FRESH_MESH5: &[&str] = &[
    "create-interface: not-present",
    "set-tx-power 22 dBm: before-start",
    "start: not-started",
];

/// `node.toml` with these lines after [`GROUND`]'s.
fn ground_with(extra: &str) -> String {
    format!("{GROUND}{extra}")
}

#[rstest]
#[case::ground_to_uas(GROUND, UAS, &["stop: verdict-down (mounting-forbids-band)"])]
#[case::ground_to_unset(GROUND, UNSET, &["stop: verdict-down (mounting-unset)"])]
#[case::uas_to_ground(UAS, GROUND, FRESH_MESH5)]
#[case::unset_to_ground(UNSET, GROUND, FRESH_MESH5)]
fn a_mounting_change_touches_only_mesh5(
    #[case] before: &str,
    #[case] after: &str,
    #[case] mesh5: &[&str],
) {
    // The new configuration is read again, so its plans share a passphrase of their own.
    let plan = plan_of(&testing::desired(after), &applied(before));
    assert_eq!(both_lines(&plan), (to_strings(RUNS), to_strings(mesh5)));
}

#[rstest]
#[case::mesh24_antenna_gain(
    "[radio.mesh24]\nantenna_gain_dbi = 7.0\n",
    Band::Mesh24,
    "set-tx-power 13 dBm: recorded-differs (15 dBm)"
)]
#[case::mesh24_feed_loss(
    "[radio.mesh24]\nfeed_loss_db = 2.0\n",
    Band::Mesh24,
    "set-tx-power 17 dBm: recorded-differs (15 dBm)"
)]
#[case::mesh5_antenna_gain(
    "[radio.mesh5]\nantenna_gain_dbi = 8.0\n",
    Band::Mesh5,
    "set-tx-power 19 dBm: recorded-differs (22 dBm)"
)]
#[case::mesh5_power_request(
    "[radio.mesh5]\ntx_power_dbm = 10.0\n",
    Band::Mesh5,
    "set-tx-power 10 dBm: recorded-differs (22 dBm)"
)]
fn an_antenna_change_on_one_band_touches_only_that_bands_tx_power(
    #[case] radio: &str,
    #[case] band: Band,
    #[case] action: &str,
) {
    let plan = plan_of(&testing::desired(&ground_with(radio)), &applied(GROUND));
    let (mesh24, mesh5) = both_lines(&plan);
    let (changed, other) = match band {
        Band::Mesh24 => (mesh24, mesh5),
        Band::Mesh5 => (mesh5, mesh24),
    };
    assert_eq!(
        (changed, other),
        (vec![action.to_owned()], to_strings(RUNS))
    );
}

#[rstest]
#[case::ground_runs_both_bands(
    GROUND,
    &[
        "stop: plan-changed (passphrase)",
        "create-interface: after-stop",
        "set-tx-power 15 dBm: before-start",
        "start: plan-changed (passphrase)",
    ],
    &[
        "stop: plan-changed (passphrase)",
        "create-interface: after-stop",
        "set-tx-power 22 dBm: before-start",
        "start: plan-changed (passphrase)",
    ]
)]
#[case::uas_runs_mesh24_alone(
    UAS,
    &[
        "stop: plan-changed (passphrase)",
        "create-interface: after-stop",
        "set-tx-power 15 dBm: before-start",
        "start: plan-changed (passphrase)",
    ],
    &["nothing to do: down (mounting-forbids-band)"]
)]
fn a_changed_passphrase_changes_each_running_bands_plan(
    #[case] node_toml: &str,
    #[case] mesh24: &[&str],
    #[case] mesh5: &[&str],
) {
    let desired = Desired::from(&testing::assessment(node_toml, OTHER_PASSPHRASE));
    let plan = plan_of(&desired, &applied(node_toml));
    assert_eq!(both_lines(&plan), (to_strings(mesh24), to_strings(mesh5)));
    // The reason names the passphrase: a part without data, which holds no secret.
    for action in plan.mesh24().actions() {
        if let BandAction::Stop {
            reason: StopReason::Changed(changes),
        } = action
        {
            assert_eq!(changes.iter().collect::<Vec<_>>(), [PlanChange::Passphrase]);
        }
    }
}

#[test]
fn no_plan_output_holds_the_passphrase_it_starts_a_band_with() {
    let desired = Desired::from(&testing::assessment(GROUND, OTHER_PASSPHRASE));
    let plan = plan_of(&desired, &applied(GROUND));
    let shown = format!("{plan}{plan:?}{plan:#?}{:?}", plan.without_plans());
    for secret in [PASSPHRASE, OTHER_PASSPHRASE] {
        let secret = std::str::from_utf8(secret).expect("ASCII").trim_end();
        assert!(!shown.contains(secret), "{shown}");
    }
    assert!(shown.contains("passphrase"), "{shown}");
}

#[rstest]
#[case::node_id(
    "[node]\nid = 8\nmounting = \"ground\"\n[mesh]\nname = \"alpha\"\n",
    PASSPHRASE,
    "node-id"
)]
#[case::mesh_name(
    "[node]\nid = 7\nmounting = \"ground\"\n[mesh]\nname = \"bravo\"\n",
    PASSPHRASE,
    "mesh-id"
)]
#[case::all_three(
    "[node]\nid = 8\nmounting = \"ground\"\n[mesh]\nname = \"bravo\"\n",
    OTHER_PASSPHRASE,
    "node-id, mesh-id, passphrase"
)]
fn every_changed_part_of_a_plan_is_named_in_its_order(
    #[case] node_toml: &str,
    #[case] passphrase: &[u8],
    #[case] changes: &str,
) {
    let desired = Desired::from(&testing::assessment(node_toml, passphrase));
    let plan = plan_of(&desired, &applied(GROUND));
    for steps in [lines(plan.mesh24()), lines(plan.mesh5())] {
        assert_eq!(
            (steps.first(), steps.last()),
            (
                Some(&format!("stop: plan-changed ({changes})")),
                Some(&format!("start: plan-changed ({changes})"))
            )
        );
    }
}

#[rstest]
#[case::mesh5_fails_a16_while_both_run(
    Some(GROUND),
    "[radio.mesh5]\nantenna_gain_dbi = 40.0\n",
    RUNS,
    &["stop: verdict-down (tx-power-below-minimum)"]
)]
#[case::mesh24_fails_a6_while_both_run(
    Some(GROUND),
    "[radio.mesh24]\nantenna_gain_dbi = -1.0\n",
    &["stop: verdict-down (antenna-data-invalid)"],
    RUNS
)]
#[case::mesh24_fails_a6_at_start(
    None,
    "[radio.mesh24]\nantenna_gain_dbi = -1.0\n",
    &["nothing to do: down (antenna-data-invalid)"],
    FRESH_MESH5
)]
fn a_band_kept_down_by_its_verdict_leaves_the_other_untouched(
    #[case] before: Option<&str>,
    #[case] radio: &str,
    #[case] mesh24: &[&str],
    #[case] mesh5: &[&str],
) {
    let observed = before.map_or_else(Observed::at_start, applied);
    let plan = plan_of(&testing::desired(&ground_with(radio)), &observed);
    assert_eq!(both_lines(&plan), (to_strings(mesh24), to_strings(mesh5)));
}

/// Readings of a band that runs as `GROUND` applied it: joined, at `level` of a 23 dBm card, in
/// Italy.
fn running_at(level: u8) -> Readings {
    Readings {
        link: Reading::Known(MeshLink::Joined),
        tx_power: Reading::Known(TxLevel::from_dbm(level)),
        card_max: Reading::Known(TxLevel::from_dbm(23)),
        regdomain: Reading::Known(testing::regdomain("IT")),
    }
}

/// The desired state of a node whose configuration cannot be read.
fn unreadable() -> Desired {
    testing::desired("[node\n")
}

#[rstest]
#[case::ground(
    applied(GROUND),
    testing::desired(GROUND),
    Settled::Runs,
    Settled::Runs
)]
#[case::uas(
    applied(UAS),
    testing::desired(UAS),
    Settled::Runs,
    Settled::Down(DownReason::MountingForbids(Mounting::Uas))
)]
#[case::unset(
    applied(UNSET),
    testing::desired(UNSET),
    Settled::Runs,
    Settled::Down(DownReason::MountingUnset)
)]
#[case::ground_read_back_as_applied(
    applied_and_read(GROUND, running_at(15), running_at(22)),
    testing::desired(GROUND),
    Settled::Runs,
    Settled::Runs
)]
#[case::not_provisioned(
    Observed::at_start(),
    testing::desired("[node]\nid = 7\nmounting = \"ground\"\n"),
    Settled::Down(DownReason::NotProvisioned(NonEmpty::new(MissingItem::MeshName))),
    Settled::Down(DownReason::NotProvisioned(NonEmpty::new(MissingItem::MeshName)))
)]
#[case::unreadable(
    Observed::at_start(),
    unreadable(),
    Settled::Down(DownReason::Unreadable),
    Settled::Down(DownReason::Unreadable)
)]
fn unchanged_desired_and_observed_state_gives_an_empty_plan(
    #[case] observed: Observed,
    #[case] desired: Desired,
    #[case] mesh24: Settled,
    #[case] mesh5: Settled,
) {
    let plan = plan_of(&desired, &observed);
    assert_eq!(plan.extent(), Extent::Settled(PerBand::new(mesh24, mesh5)));
}

#[rstest]
#[case::the_interface_is_gone(
    Readings { link: Reading::Known(MeshLink::NoInterface), ..Readings::UNKNOWN },
    &["create-interface: gone", "set-tx-power 15 dBm: before-start", "start: interface-gone"]
)]
#[case::the_mesh_is_not_joined_yet(
    Readings { link: Reading::Known(MeshLink::NotJoined), ..Readings::UNKNOWN },
    RUNS
)]
#[case::the_tx_power_read_back_differs(
    running_at(18),
    &["set-tx-power 15 dBm: read-back-differs (18 dBm)"]
)]
#[case::a_read_back_in_mbm_compares_in_whole_dbm(
    Readings {
        tx_power: Reading::Known(TxLevel::from_mbm_floor(1599)),
        card_max: Reading::Known(TxLevel::from_mbm_floor(2350)),
        ..running_at(15)
    },
    RUNS
)]
#[case::a_read_back_without_the_cards_maximum_is_not_compared(
    Readings { card_max: Reading::Unknown, ..running_at(18) },
    RUNS
)]
// mac80211 reports no level before the join (ADR-193 item 1): what a driver gives then is no
// read-back, and its absence changes nothing.
#[case::a_read_back_before_the_join_is_not_compared(
    Readings { link: Reading::Known(MeshLink::NotJoined), ..running_at(18) },
    RUNS
)]
#[case::no_read_back_before_the_join_changes_nothing(
    Readings {
        link: Reading::Known(MeshLink::NotJoined),
        tx_power: Reading::Unknown,
        ..running_at(15)
    },
    RUNS
)]
#[case::a_read_back_with_the_link_unread_is_not_compared(
    Readings { link: Reading::Unknown, ..running_at(18) },
    RUNS
)]
#[case::the_cards_maximum_is_below_the_recorded_level(
    Readings { card_max: Reading::Known(TxLevel::from_dbm(12)), ..Readings::UNKNOWN },
    &["set-tx-power 12 dBm: recorded-differs (15 dBm)"]
)]
#[case::the_cards_maximum_is_read_back(
    Readings { card_max: Reading::Known(TxLevel::from_dbm(12)), ..running_at(12) },
    RUNS
)]
#[case::the_regdomain_read_back_differs(
    Readings { regdomain: Reading::Known(testing::regdomain("DE")), ..running_at(15) },
    &["set-regdomain IT: read-back-differs (DE)"]
)]
fn the_plan_corrects_what_the_readings_show_of_a_running_band(
    #[case] mesh24: Readings,
    #[case] expected: &[&str],
) {
    let observed = applied_and_read(GROUND, mesh24, Readings::UNKNOWN);
    let plan = plan_of(&testing::desired(GROUND), &observed);
    assert_eq!(both_lines(&plan), (to_strings(expected), to_strings(RUNS)));
}

#[rstest]
#[case::joined(MeshLink::Joined)]
#[case::not_joined(MeshLink::NotJoined)]
fn a_band_radiod_has_no_record_of_starts_again_from_a_clean_slate(#[case] link: MeshLink) {
    let readings = Readings {
        link: Reading::Known(link),
        ..Readings::UNKNOWN
    };
    let mut observed = Observed::at_start();
    observed.read(PerBand::new(readings, readings));
    let plan = plan_of(&testing::desired(UNSET), &observed);
    assert_eq!(
        both_lines(&plan),
        (
            to_strings(&[
                "stop: unrecorded",
                "create-interface: after-stop",
                "set-tx-power 15 dBm: before-start",
                "start: unrecorded"
            ]),
            // Down, so it is torn down (05 §5.4).
            to_strings(&["stop: verdict-down (mounting-unset)"])
        )
    );
}

/// What radiod applied before each case's plan, for the test that every start has its TX power.
#[derive(Debug, Clone, Copy)]
enum Before {
    /// Nothing, at its start.
    Nothing,
    /// Nothing, while the band has an interface it has no record of.
    AnUnrecordedInterface,
    /// `GROUND`, with another passphrase desired.
    AnotherPassphrase,
    /// `GROUND`, after its interfaces went (a driver reload).
    InterfacesGone,
}

/// ADR-193 item 2 and ADR-196: whenever a band starts (at radiod's start, after an interface it
/// has no record of, a changed plan or a driver reload), its interface is created and its TX
/// power set on it right before the start.
#[rstest]
#[case::a_fresh_node(Before::Nothing, "not-present", "not-started")]
#[case::an_unrecorded_interface(Before::AnUnrecordedInterface, "after-stop", "unrecorded")]
#[case::a_changed_plan(Before::AnotherPassphrase, "after-stop", "plan-changed (passphrase)")]
#[case::a_driver_reload(Before::InterfacesGone, "gone", "interface-gone")]
fn every_start_comes_right_after_its_bands_interface_and_tx_power(
    #[case] before: Before,
    #[case] created: &str,
    #[case] why: &str,
) {
    let gone = Readings {
        link: Reading::Known(MeshLink::NoInterface),
        ..Readings::UNKNOWN
    };
    let unrecorded = Readings {
        link: Reading::Known(MeshLink::Joined),
        ..Readings::UNKNOWN
    };
    let (desired, observed) = match before {
        Before::Nothing => (testing::desired(GROUND), Observed::at_start()),
        Before::AnUnrecordedInterface => {
            let mut observed = Observed::at_start();
            observed.read(PerBand::new(unrecorded, unrecorded));
            (testing::desired(GROUND), observed)
        }
        Before::AnotherPassphrase => (
            Desired::from(&testing::assessment(GROUND, OTHER_PASSPHRASE)),
            applied(GROUND),
        ),
        Before::InterfacesGone => (
            testing::desired(GROUND),
            applied_and_read(GROUND, gone, gone),
        ),
    };
    let plan = plan_of(&desired, &observed);
    for (steps, level) in [(lines(plan.mesh24()), 15), (lines(plan.mesh5()), 22)] {
        assert_eq!(
            steps[steps.len().saturating_sub(3)..],
            [
                format!("create-interface: {created}"),
                format!("set-tx-power {level} dBm: before-start"),
                format!("start: {why}")
            ],
            "{plan}"
        );
    }
}

/// What radiod applied once each band's interface was created and its TX power failed, at its
/// start.
fn interfaces_created(node_toml: &str) -> Observed {
    let failed = BandResult::Failed {
        at: BandActionKind::SetTxPower,
        error: "netlink-refused",
    };
    let mut observed = Observed::at_start();
    let plan = plan_of(&testing::desired(node_toml), &observed);
    testing::ran(plan, failed, failed).record(&mut observed);
    observed
}

/// ADR-196: an interface radiod created is its own, so the band starts on it without a stop or a
/// new interface, unless it is gone; a band its verdict keeps down has it removed.
#[rstest]
#[case::the_interface_unread(
    GROUND,
    Band::Mesh24,
    Readings::UNKNOWN,
    &["set-tx-power 15 dBm: before-start", "start: not-started"]
)]
#[case::the_interface_read(
    GROUND,
    Band::Mesh24,
    Readings { link: Reading::Known(MeshLink::NotJoined), ..Readings::UNKNOWN },
    &["set-tx-power 15 dBm: before-start", "start: not-started"]
)]
#[case::the_interface_gone(
    GROUND,
    Band::Mesh24,
    Readings { link: Reading::Known(MeshLink::NoInterface), ..Readings::UNKNOWN },
    &["create-interface: gone", "set-tx-power 15 dBm: before-start", "start: not-started"]
)]
#[case::the_band_down(
    UNSET,
    Band::Mesh5,
    Readings::UNKNOWN,
    &["stop: verdict-down (mounting-unset)"]
)]
fn a_band_starts_on_the_interface_radiod_created_for_it(
    #[case] desired: &str,
    #[case] band: Band,
    #[case] readings: Readings,
    #[case] expected: &[&str],
) {
    let mut observed = interfaces_created(GROUND);
    assert_eq!(
        observed.mesh5().applied().as_ref().map(|_| ()),
        Applied::InterfaceCreated
    );
    observed.read(PerBand::new(readings, readings));
    let plan = plan_of(&testing::desired(desired), &observed);
    let steps = match band {
        Band::Mesh24 => lines(plan.mesh24()),
        Band::Mesh5 => lines(plan.mesh5()),
    };
    assert_eq!(steps, to_strings(expected));
}

#[test]
fn a_bands_actions_come_in_the_order_of_05_section_5_2() {
    let desired = Desired::from(&testing::assessment(GROUND, OTHER_PASSPHRASE));
    let observed = applied_and_read(
        GROUND,
        Readings {
            regdomain: Reading::Known(testing::regdomain("DE")),
            ..running_at(15)
        },
        running_at(22),
    );
    assert_snapshot!(plan_of(&desired, &observed).to_string());
}

#[test]
fn a_fresh_node_in_the_wrong_regdomain_sets_it_before_it_starts_its_bands() {
    let mut observed = Observed::at_start();
    let readings = Readings {
        link: Reading::Known(MeshLink::NoInterface),
        card_max: Reading::Known(TxLevel::from_dbm(20)),
        regdomain: Reading::Known(testing::regdomain("US")),
        tx_power: Reading::Unknown,
    };
    observed.read(PerBand::new(readings, readings));
    // mesh5's 22 dBm is above the card's 20 dBm.
    assert_snapshot!(plan_of(&testing::desired(GROUND), &observed).to_string());
}

#[test]
fn a_start_carries_the_validators_own_plan_and_its_proofs() {
    let assessment = testing::assessment(GROUND, PASSPHRASE);
    let plan = plan_of(&Desired::from(&assessment), &Observed::at_start());
    let (Some(BandAction::Start { plan: mesh24, .. }), Some(BandAction::Start { plan: mesh5, .. })) = (
        plan.mesh24().actions().last(),
        plan.mesh5().actions().last(),
    ) else {
        panic!("both bands start: {plan}")
    };
    let BandVerdict::Run(validated) = assessment.mesh24() else {
        panic!("mesh24 runs")
    };
    // Cloned, not copied: the passphrase is the assessment's (ADR-115 item 3).
    assert!(std::ptr::eq(
        mesh24.mesh().passphrase(),
        validated.mesh().passphrase()
    ));
    assert!(std::ptr::eq(
        mesh5.mesh().passphrase(),
        validated.mesh().passphrase()
    ));
    assert_eq!(mesh5.ground().mounting(), Mounting::Ground);
}

fn to_strings(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|&line| line.to_owned()).collect()
}
