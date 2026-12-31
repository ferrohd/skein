// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the plan, on desired states the validator builds from skein-common's fixtures (the
//! Nix output, `checks.rust-fixtures`): node 7 of the mesh `alpha`, whose default 5 dBi antennas
//! give 15 dBm on `mesh24` (20 dBm EIRP) and 22 dBm on `mesh5` (27 dBm EIRP, 05 §2.3).

use insta::assert_snapshot;
use rstest::rstest;
use skein_common::config::{DownReason, MissingItem};
use skein_common::radio::{Band, Mounting};
use skein_common::tx_power::TxLevel;

use super::*;
use crate::observed::UnitState;
use crate::testing::{self, GROUND, OTHER_PASSPHRASE, PASSPHRASE, UAS, UNSET, lines};

/// The plan of `desired` over what the core knows.
fn plan_of(desired: &Desired, observed: &Observed) -> Plan {
    plan(desired, observed, testing::start())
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

/// What the shell reads of a band that is down and stays so: its unit inactive, nothing else read.
const UNIT_INACTIVE: Readings = link_and_unit(Reading::Unknown, INACTIVE);

/// What the core knows at radiod's start once the shell read these of each band.
fn read_at_start(mesh24: Readings, mesh5: Readings) -> Observed {
    let mut observed = Observed::at_start();
    observed.read(PerBand::new(mesh24, mesh5));
    observed
}

/// A band whose steps are none: it runs as desired.
const RUNS: &[&str] = &["nothing to do: runs"];

/// The steps of the test node's `mesh5` when radiod has applied nothing to it and nothing is read:
/// its unit unread, it may run (ADR-196 item 4).
const FRESH_MESH5: &[&str] = &[
    "stop: unit-may-run (unread)",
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
    // mesh5's unit unread: it may run, so the band is stopped (ADR-196).
    &["stop: verdict-down (mounting-forbids-band)"]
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
    // Its unit unread: it may run, from before radiod's start (ADR-196).
    &["stop: verdict-down (antenna-data-invalid)"],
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
/// Italy, its unit running.
fn running_at(level: u8) -> Readings {
    Readings {
        link: Reading::Known(MeshLink::Joined),
        tx_power: Reading::Known(TxLevel::from_dbm(level)),
        card_max: Reading::Known(TxLevel::from_dbm(23)),
        regdomain: Reading::Known(testing::regdomain("IT")),
        unit: Reading::Known(UnitState::Running),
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
    applied_and_read(UAS, Readings::UNKNOWN, UNIT_INACTIVE),
    testing::desired(UAS),
    Settled::Runs,
    Settled::Down(DownReason::MountingForbids(Mounting::Uas))
)]
#[case::unset(
    applied_and_read(UNSET, Readings::UNKNOWN, UNIT_INACTIVE),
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
    read_at_start(UNIT_INACTIVE, UNIT_INACTIVE),
    testing::desired("[node]\nid = 7\nmounting = \"ground\"\n"),
    Settled::Down(DownReason::NotProvisioned(NonEmpty::new(MissingItem::MeshName))),
    Settled::Down(DownReason::NotProvisioned(NonEmpty::new(MissingItem::MeshName)))
)]
#[case::unreadable(
    read_at_start(UNIT_INACTIVE, UNIT_INACTIVE),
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
    link_and_unit(NO_INTERFACE, INACTIVE),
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

/// What radiod applied before a case's plan, from its start with `GROUND`.
#[derive(Debug, Clone, Copy)]
enum Before {
    /// Nothing.
    Nothing,
    /// It created each band's interface, and their TX power failed.
    InterfaceCreated,
    /// It started each band with `GROUND`'s plan.
    Started,
    /// It started each band with the plan of another passphrase.
    StartedWithAnotherPassphrase,
}

impl Before {
    const ALL: [Self; 4] = [
        Self::Nothing,
        Self::InterfaceCreated,
        Self::Started,
        Self::StartedWithAnotherPassphrase,
    ];

    /// What the core knows after it, with nothing read.
    fn observed(self) -> Observed {
        match self {
            Self::Nothing => Observed::at_start(),
            Self::InterfaceCreated => interfaces_created(GROUND),
            Self::Started => applied(GROUND),
            Self::StartedWithAnotherPassphrase => testing::applied(&Desired::from(
                &testing::assessment(GROUND, OTHER_PASSPHRASE),
            )),
        }
    }
}

/// Readings of a band's link and unit, nothing else read.
const fn link_and_unit(link: Reading<MeshLink>, unit: Reading<UnitState>) -> Readings {
    Readings {
        link,
        unit,
        ..Readings::UNKNOWN
    }
}

const NO_INTERFACE: Reading<MeshLink> = Reading::Known(MeshLink::NoInterface);
const INACTIVE: Reading<UnitState> = Reading::Known(UnitState::Inactive);
const RUNNING: Reading<UnitState> = Reading::Known(UnitState::Running);

/// ADR-193 item 2 and ADR-196: whenever a band starts, its interface is created where it has
/// none and its TX power set on it right before the start; and no interface is created under a
/// unit that may run a supplicant, which is stopped first (item 4), whatever the record says.
#[rstest]
#[case::a_fresh_node(
    Before::Nothing,
    link_and_unit(NO_INTERFACE, INACTIVE),
    &["create-interface: not-present", "set-tx-power 15 dBm: before-start", "start: not-started"]
)]
#[case::a_fresh_node_its_unit_unread(
    Before::Nothing,
    Readings::UNKNOWN,
    &[
        "stop: unit-may-run (unread)",
        "create-interface: not-present",
        "set-tx-power 15 dBm: before-start",
        "start: not-started",
    ]
)]
#[case::radiod_restarted_across_a_driver_reload(
    Before::Nothing,
    link_and_unit(NO_INTERFACE, RUNNING),
    &[
        "stop: unit-may-run (running)",
        "create-interface: not-present",
        "set-tx-power 15 dBm: before-start",
        "start: not-started",
    ]
)]
#[case::an_unrecorded_interface(
    Before::Nothing,
    link_and_unit(Reading::Known(MeshLink::Joined), RUNNING),
    &[
        "stop: unrecorded",
        "create-interface: after-stop",
        "set-tx-power 15 dBm: before-start",
        "start: unrecorded",
    ]
)]
#[case::a_changed_plan(
    Before::StartedWithAnotherPassphrase,
    link_and_unit(Reading::Known(MeshLink::Joined), RUNNING),
    &[
        "stop: plan-changed (passphrase)",
        "create-interface: after-stop",
        "set-tx-power 15 dBm: before-start",
        "start: plan-changed (passphrase)",
    ]
)]
#[case::a_driver_reload_its_unit_running(
    Before::Started,
    link_and_unit(NO_INTERFACE, RUNNING),
    &[
        "stop: unit-may-run (running)",
        "create-interface: gone",
        "set-tx-power 15 dBm: before-start",
        "start: interface-gone",
    ]
)]
// A failed unit runs nothing (ADR-196 item 4).
#[case::a_driver_reload_its_unit_failed(
    Before::Started,
    link_and_unit(NO_INTERFACE, Reading::Known(UnitState::Failed)),
    &["create-interface: gone", "set-tx-power 15 dBm: before-start", "start: interface-gone"]
)]
#[case::a_driver_reload_its_unit_inactive(
    Before::Started,
    link_and_unit(NO_INTERFACE, INACTIVE),
    &["create-interface: gone", "set-tx-power 15 dBm: before-start", "start: interface-gone"]
)]
#[case::a_timed_out_start_that_came_up_after_a_driver_reload(
    Before::InterfaceCreated,
    link_and_unit(NO_INTERFACE, RUNNING),
    &[
        "stop: unit-may-run (running)",
        "create-interface: gone",
        "set-tx-power 15 dBm: before-start",
        "start: not-started",
    ]
)]
#[case::the_interface_radiod_created(
    Before::InterfaceCreated,
    link_and_unit(Reading::Known(MeshLink::NotJoined), RUNNING),
    &["set-tx-power 15 dBm: before-start", "start: not-started"]
)]
fn every_start_comes_right_after_its_interface_and_tx_power_and_no_unit_may_run_on_a_new_interface(
    #[case] before: Before,
    #[case] mesh24: Readings,
    #[case] expected: &[&str],
) {
    let mut observed = before.observed();
    observed.read(PerBand::new(mesh24, Readings::UNKNOWN));
    let plan = plan_of(&testing::desired(GROUND), &observed);
    assert_eq!(lines(plan.mesh24()), to_strings(expected));
}

/// What must hold of a band's actions in every state the core can be in (ADR-193, ADR-196):
/// every start right after the TX power for it, where the formula gives one; no TX power for a
/// start that does not follow; every interface's creation right before its TX power; no creation
/// unless the unit is read stopped (`inactive` or `failed`) or a stop comes before it; a band
/// whose verdict is down never ends a plan with its unit possibly running (read running, or
/// unread), and settles once it is read stopped with no interface read and nothing recorded; and
/// a band that should run never settles with its unit read `inactive` or `failed`. Generated over
/// every record, link, unit state, card maximum and verdict of `mesh5`.
#[test]
fn in_every_state_a_start_follows_its_tx_power_and_no_interface_is_created_under_a_unit_that_may_run()
 {
    let links = [
        Reading::Unknown,
        NO_INTERFACE,
        Reading::Known(MeshLink::NotJoined),
        Reading::Known(MeshLink::Joined),
    ];
    let units = [Reading::Unknown]
        .into_iter()
        .chain(UnitState::VARIANTS.iter().copied().map(Reading::Known));
    let card_maxima = [Reading::Unknown, Reading::Known(TxLevel::from_dbm(23))];
    // Run: `GROUND`; down: its mounting unset (05 §5.4).
    let verdicts = [GROUND, UNSET];
    let mut cases = 0_u32;
    for before in Before::ALL {
        for link in links {
            for unit in units.clone() {
                for card_max in card_maxima {
                    for node_toml in verdicts {
                        let readings = Readings {
                            link,
                            card_max,
                            unit,
                            ..Readings::UNKNOWN
                        };
                        let mut observed = before.observed();
                        observed.read(PerBand::new(Readings::UNKNOWN, readings));
                        let desired = testing::desired(node_toml);
                        let plan = plan_of(&desired, &observed);
                        let case = format!("{before:?}, {readings:?}, {node_toml:?}:\n{plan}");
                        let gives_level = match desired.mesh5() {
                            BandVerdict::Run(run) => {
                                desired_tx_power(run.tx_ceiling(), readings).is_some()
                            }
                            BandVerdict::Down(_) => false,
                        };
                        let actions = plan.mesh5().actions();
                        let unit_stopped = readings.unit_is_stopped();
                        let has = |kind| actions.iter().any(|action| action.kind() == kind);
                        match desired.mesh5() {
                            BandVerdict::Down(_) => {
                                assert!(
                                    unit_stopped || has(BandActionKind::Stop),
                                    "a down band's unit possibly running: {case}"
                                );
                                if matches!(before, Before::Nothing)
                                    && !readings.has_interface()
                                    && unit_stopped
                                {
                                    assert!(
                                        matches!(plan.mesh5(), BandSteps::Settled(_)),
                                        "a down band, its unit stopped, settles: {case}"
                                    );
                                }
                            }
                            BandVerdict::Run(_) => assert!(
                                !unit_stopped || has(BandActionKind::Start),
                                "a band that should run, its unit stopped, not started: {case}"
                            ),
                        }
                        for (i, action) in actions.iter().enumerate() {
                            let previous = i.checked_sub(1).and_then(|i| actions.get(i));
                            let next = actions.get(i.saturating_add(1));
                            match action {
                                BandAction::Start { .. } if gives_level => assert!(
                                    matches!(
                                        previous,
                                        Some(BandAction::SetTxPower {
                                            reason: TxPowerReason::BeforeStart,
                                            ..
                                        })
                                    ),
                                    "a start right after its TX power: {case}"
                                ),
                                BandAction::SetTxPower {
                                    reason: TxPowerReason::BeforeStart,
                                    ..
                                } => assert!(
                                    matches!(next, Some(BandAction::Start { .. })),
                                    "a TX power before a start: {case}"
                                ),
                                BandAction::CreateInterface { .. } => {
                                    assert!(
                                        matches!(next, Some(BandAction::SetTxPower { .. })),
                                        "a TX power right after the interface: {case}"
                                    );
                                    assert!(
                                        readings.unit_is_stopped()
                                            || actions[..i]
                                                .iter()
                                                .any(|a| matches!(a, BandAction::Stop { .. })),
                                        "no interface under a unit that may run: {case}"
                                    );
                                }
                                BandAction::Start { .. }
                                | BandAction::SetTxPower { .. }
                                | BandAction::Stop { .. }
                                | BandAction::SetRegdomain { .. } => {}
                            }
                        }
                        cases = cases.saturating_add(1);
                    }
                }
            }
        }
    }
    // Every combination: 4 records × 4 links × 4 unit states × 2 card maxima × 2 verdicts.
    assert_eq!(cases, 256);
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
    link_and_unit(NO_INTERFACE, INACTIVE),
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

/// ADR-196: the core acts on a band's unit. A band that should run, whose supplicant ended, is
/// started again on its interface, its TX power first (retried at the next trigger, ADR-189); a
/// band whose verdict is down is stopped while its unit may run (read running, or unread: it
/// outlives radiod's restarts), and counted down once it is read stopped.
#[rstest]
#[case::its_unit_inactive(
    GROUND,
    Before::Started,
    link_and_unit(Reading::Known(MeshLink::Joined), INACTIVE),
    &["set-tx-power 22 dBm: before-start", "start: unit-stopped"]
)]
#[case::its_unit_failed_its_interface_unread(
    GROUND,
    Before::Started,
    link_and_unit(Reading::Unknown, Reading::Known(UnitState::Failed)),
    &["set-tx-power 22 dBm: before-start", "start: unit-stopped"]
)]
#[case::its_unit_running(
    GROUND,
    Before::Started,
    link_and_unit(Reading::Known(MeshLink::Joined), RUNNING),
    RUNS
)]
#[case::its_unit_unread(
    GROUND,
    Before::Started,
    link_and_unit(Reading::Known(MeshLink::Joined), Reading::Unknown),
    RUNS
)]
#[case::down_its_unit_running(
    UNSET,
    Before::Nothing,
    link_and_unit(Reading::Unknown, RUNNING),
    &["stop: verdict-down (mounting-unset)"]
)]
#[case::down_its_unit_unread(
    UNSET,
    Before::Nothing,
    link_and_unit(NO_INTERFACE, Reading::Unknown),
    &["stop: verdict-down (mounting-unset)"]
)]
#[case::down_its_unit_failed(
    UNSET,
    Before::Nothing,
    link_and_unit(Reading::Unknown, Reading::Known(UnitState::Failed)),
    &["nothing to do: down (mounting-unset)"]
)]
#[case::down_its_unit_inactive(
    UNSET,
    Before::Nothing,
    link_and_unit(NO_INTERFACE, INACTIVE),
    &["nothing to do: down (mounting-unset)"]
)]
fn a_band_acts_on_its_units_state(
    #[case] node_toml: &str,
    #[case] before: Before,
    #[case] mesh5: Readings,
    #[case] expected: &[&str],
) {
    let mut observed = before.observed();
    observed.read(PerBand::new(Readings::UNKNOWN, mesh5));
    let plan = plan_of(&testing::desired(node_toml), &observed);
    assert_eq!(lines(plan.mesh5()), to_strings(expected));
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
        unit: Reading::Known(UnitState::Inactive),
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
