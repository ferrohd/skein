// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the plan, on desired states the validator builds from the reference node's fixtures (the
//! Nix output, `checks.rust-fixtures`): node 7 of the mesh `alpha`, whose default 5 dBi antennas
//! give 15 dBm on `mesh24` (20 dBm EIRP) and 22 dBm on `mesh5` (27 dBm EIRP, 05 §2.3).

use insta::assert_snapshot;
use rstest::rstest;

use skein_common::radio::{Band, Mounting, TxLevel};
use skein_config::{DownReason, MissingItem};

use super::*;
use crate::observed::{
    Adopted, Adoption, Coverage, Ipv6, KnownLevel, LevelBoundReading, LevelUnknown, MeshNolearn,
    Observation, StartedLevel, UnitState,
};
use crate::testing::{
    self, FRESH, GROUND, IPV6_OFF, IPV6_ON, JOINED, OTHER_PASSPHRASE, PASSPHRASE, REPLACED, UAS,
    UNSET, joined, joined_at, lines, link_and_unit,
};

/// The test node's `mesh24` link, read joined at its 15 dBm, with its `mesh_nolearn` read
/// `nolearn`.
const fn at_15_dbm(nolearn: Reading<MeshNolearn>) -> Reading<MeshLink> {
    Reading::Known(joined(Reading::Known(TxLevel::from_dbm(15)), nolearn))
}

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

/// A band whose steps are none: it runs as desired.
const RUNS: &[&str] = &["nothing to do: runs"];

/// A band that should run and whose steps are none: its link is unread (ADR-217).
const LINK_UNREAD: &[&str] = &["nothing to do: link-unread"];

/// The steps of the test node's `mesh5` when radiod has applied nothing to it and the shell read
/// it [`FRESH`]: its unit unread, it may run (ADR-196 item 4).
const FRESH_MESH5: &[&str] = &[
    "stop: unit-may-run (unread)",
    "create-interface: not-present",
    "ipv6-off: new-interface",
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
    applied(GROUND),
    &[
        "stop: plan-changed (passphrase)",
        "create-interface: after-stop",
        "ipv6-off: new-interface",
    ],
    &[
        "stop: plan-changed (passphrase)",
        "create-interface: after-stop",
        "ipv6-off: new-interface",
    ]
)]
#[case::uas_runs_mesh24_alone(
    UAS,
    applied_and_read(UAS, JOINED, UNIT_INACTIVE),
    &[
        "stop: plan-changed (passphrase)",
        "create-interface: after-stop",
        "ipv6-off: new-interface",
    ],
    &["nothing to do: down (mounting-forbids-band)"]
)]
fn a_changed_passphrase_changes_each_running_bands_plan(
    #[case] node_toml: &str,
    #[case] observed: Observed,
    #[case] mesh24: &[&str],
    #[case] mesh5: &[&str],
) {
    let desired = Desired::from(&testing::assessment(node_toml, OTHER_PASSPHRASE));
    let plan = plan_of(&desired, &observed);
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
            steps.first(),
            Some(&format!("stop: plan-changed ({changes})"))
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
    // Each band read fresh, its unit unread: it may run, from before radiod's start (ADR-196).
    &["stop: verdict-down (antenna-data-invalid)"],
    FRESH_MESH5
)]
fn a_band_kept_down_by_its_verdict_leaves_the_other_untouched(
    #[case] before: Option<&str>,
    #[case] radio: &str,
    #[case] mesh24: &[&str],
    #[case] mesh5: &[&str],
) {
    let observed = before.map_or_else(|| testing::read_at_start(testing::fresh()), applied);
    let plan = plan_of(&testing::desired(&ground_with(radio)), &observed);
    assert_eq!(both_lines(&plan), (to_strings(mesh24), to_strings(mesh5)));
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
    applied_and_read(UAS, JOINED, UNIT_INACTIVE),
    testing::desired(UAS),
    Settled::Runs,
    Settled::Down(DownReason::MountingForbids(Mounting::Uas))
)]
#[case::unset(
    applied_and_read(UNSET, JOINED, UNIT_INACTIVE),
    testing::desired(UNSET),
    Settled::Runs,
    Settled::Down(DownReason::MountingUnset)
)]
#[case::ground_read_back_as_applied(
    applied_and_read(GROUND, joined_at(15), joined_at(22)),
    testing::desired(GROUND),
    Settled::Runs,
    Settled::Runs
)]
#[case::not_provisioned(
    testing::read_at_start(PerBand::new(UNIT_INACTIVE, UNIT_INACTIVE)),
    testing::desired("[node]\nid = 7\nmounting = \"ground\"\n"),
    Settled::Down(DownReason::NotProvisioned(NonEmpty::new(MissingItem::MeshName))),
    Settled::Down(DownReason::NotProvisioned(NonEmpty::new(MissingItem::MeshName)))
)]
#[case::unreadable(
    testing::read_at_start(PerBand::new(UNIT_INACTIVE, UNIT_INACTIVE)),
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
    &["create-interface: gone", "ipv6-off: new-interface"]
)]
#[case::the_mesh_is_not_joined_yet(
    Readings { link: Reading::Known(MeshLink::NotJoined(testing::INTERFACE)), ..Readings::UNKNOWN },
    RUNS
)]
#[case::the_tx_power_read_back_differs(
    joined_at(18),
    &["set-tx-power 15 dBm: read-back-differs (18 dBm)"]
)]
#[case::a_read_back_in_mbm_compares_in_whole_dbm(
    Readings {
        link: Reading::Known(joined(
            Reading::Known(TxLevel::from_mbm_floor(1599)),
            Reading::Known(MeshNolearn::On)
        )),
        card_max: Reading::Known(TxLevel::from_mbm_floor(2350)),
        ..joined_at(15)
    },
    RUNS
)]
#[case::a_read_back_without_the_cards_maximum_is_not_compared(
    Readings { card_max: Reading::Unknown, ..joined_at(18) },
    RUNS
)]
// mac80211 reports no level before the join (ADR-193 item 1), so a link not joined holds none,
// and its absence changes nothing.
#[case::no_read_back_before_the_join_changes_nothing(
    Readings { link: Reading::Known(MeshLink::NotJoined(testing::INTERFACE)), ..joined_at(15) },
    RUNS
)]
// ADR-217: the band waits for its link's reading.
#[case::a_running_band_whose_link_is_unread_waits(
    Readings { link: Reading::Unknown, ..joined_at(18) },
    LINK_UNREAD
)]
#[case::the_cards_maximum_is_below_the_recorded_level(
    Readings { card_max: Reading::Known(TxLevel::from_dbm(12)), ..JOINED },
    &["set-tx-power 12 dBm: recorded-differs (15 dBm)"]
)]
#[case::the_cards_maximum_is_read_back(
    Readings { card_max: Reading::Known(TxLevel::from_dbm(12)), ..joined_at(12) },
    RUNS
)]
#[case::the_regdomain_read_back_differs(
    Readings { regdomain: Reading::Known(testing::regdomain("DE")), ..joined_at(15) },
    &["set-regdomain IT: read-back-differs (DE)"]
)]
// 04 §4.2: one class for the card, the longer distance's, 5000 m on `mesh24` (ADR-210).
#[case::the_coverage_class_read_back_differs(
    Readings {
        coverage: Reading::Known(Coverage::Class(CoverageClass::new(7))),
        ..joined_at(15)
    },
    &["set-coverage-class 12: read-back-differs (7)"]
)]
#[case::a_card_without_a_coverage_class_is_not_set_one(
    Readings { coverage: Reading::Known(Coverage::Unsupported), ..joined_at(15) },
    RUNS
)]
// ADR-211 item 2: mt7996e's place for it is decided at WPR.
#[case::a_card_whose_coverage_class_is_unverified_is_not_set_one(
    Readings { coverage: Reading::Known(Coverage::Unverified), ..joined_at(15) },
    RUNS
)]
#[case::an_unread_coverage_class_is_not_set(
    Readings { coverage: Reading::Unknown, ..joined_at(15) },
    RUNS
)]
// A move into another network namespace turns IPv6 on again (ADR-180 item 3).
#[case::ipv6_is_read_on(
    Readings { ipv6: IPV6_ON, ..joined_at(15) },
    &["ipv6-off: read-on"]
)]
#[case::ipv6_unread_on_a_running_band_changes_nothing(
    Readings { ipv6: Reading::Unknown, ..joined_at(15) },
    RUNS
)]
#[case::mesh_nolearn_is_read_off_after_the_join(
    Readings { link: at_15_dbm(Reading::Known(MeshNolearn::Off)), ..joined_at(15) },
    &["set-mesh-nolearn: read-off"]
)]
#[case::mesh_nolearn_unread_changes_nothing(
    Readings { link: at_15_dbm(Reading::Unknown), ..joined_at(15) },
    RUNS
)]
#[case::every_setting_of_the_card_and_the_interface_differs(
    Readings {
        link: Reading::Known(joined(
            Reading::Known(TxLevel::from_dbm(18)),
            Reading::Known(MeshNolearn::Off),
        )),
        regdomain: Reading::Known(testing::regdomain("DE")),
        coverage: Reading::Known(Coverage::Class(CoverageClass::new(0))),
        ipv6: IPV6_ON,
        ..joined_at(18)
    },
    &[
        "set-regdomain IT: read-back-differs (DE)",
        "set-coverage-class 12: read-back-differs (0)",
        "ipv6-off: read-on",
        "set-tx-power 15 dBm: read-back-differs (18 dBm)",
        "set-mesh-nolearn: read-off",
    ]
)]
fn the_plan_corrects_what_the_readings_show_of_a_running_band(
    #[case] mesh24: Readings,
    #[case] expected: &[&str],
) {
    let observed = applied_and_read(GROUND, mesh24, JOINED);
    let plan = plan_of(&testing::desired(GROUND), &observed);
    assert_eq!(both_lines(&plan), (to_strings(expected), to_strings(RUNS)));
}

/// 04 §4.2: one class for the card, the longer of the profile's two distances, though `mesh5` is
/// down; the band that runs sets it.
#[test]
fn a_uas_node_sets_the_coverage_class_of_the_longer_distance_on_mesh24_alone() {
    let mesh24 = Readings {
        coverage: Reading::Known(Coverage::Class(CoverageClass::new(0))),
        ..joined_at(15)
    };
    let plan = plan_of(
        &testing::desired(UAS),
        &applied_and_read(UAS, mesh24, UNIT_INACTIVE),
    );
    assert_eq!(
        both_lines(&plan),
        (
            to_strings(&["set-coverage-class 12: read-back-differs (0)"]),
            to_strings(&["nothing to do: down (mounting-forbids-band)"])
        )
    );
}

#[rstest]
#[case::joined(testing::JOINED_LINK)]
#[case::not_joined(MeshLink::NotJoined(testing::INTERFACE))]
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
                "ipv6-off: new-interface",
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
    /// It created each band's interface and turned IPv6 off on it, and has not started it.
    InterfaceCreated,
    /// It started each band with `GROUND`'s plan.
    Started,
    /// It started each band with the plan of another passphrase.
    StartedWithAnotherPassphrase,
    /// The shell adopted each band running (ADR-191), as after every radiod restart, handing no
    /// TX power bounds, as before it keeps them (ADR-226): started, with the TX power estimated.
    /// `mesh24` with `GROUND`'s plan; `mesh5` with the plan of a 3 dBi antenna, as before an
    /// `/apply` that raised its gain to `GROUND`'s 5 dBi, so its level in force is above
    /// `GROUND`'s 22 dBm where the card allows it.
    Adopted,
    /// It set each band's TX power on the interface it created, and the start did not report
    /// done: it timed out (ADR-192), and may have come up all the same.
    StartTimedOut,
    /// The shell adopted each band running with `GROUND`'s plan after radiod's restart, with the
    /// bound it kept of each band's TX power (ADR-226): `mesh5` at most 23 dBm, above `GROUND`'s
    /// 22 dBm, as set before an antenna change written while radiod was down. The oracle reads the
    /// level back from the record, so this checks the stop against the record; the adoption's rule
    /// itself is `observed::tests`'.
    AdoptedWithBound,
    /// The same, with no bound kept for either band (ADR-226 item 6): the level in force unknown.
    AdoptedWithNoBound,
    /// It started each band with `GROUND`'s plan, and a set of `mesh5`'s TX power at the level of
    /// a 3 dBi antenna, after an `/apply` that lowered its gain, did not report done (ADR-227):
    /// `mesh5` at most that level, above `GROUND`'s 22 dBm.
    SetFailed,
    /// The shell adopted each band running with `GROUND`'s plan, handing no bounds, and
    /// `mesh5`'s one set did not report done (ADR-227): its level unknown, `set-failed`.
    SetFailedOnAnEstimate,
}

impl Before {
    const ALL: [Self; 10] = [
        Self::Nothing,
        Self::InterfaceCreated,
        Self::Started,
        Self::StartedWithAnotherPassphrase,
        Self::Adopted,
        Self::StartTimedOut,
        Self::AdoptedWithBound,
        Self::AdoptedWithNoBound,
        Self::SetFailed,
        Self::SetFailedOnAnEstimate,
    ];

    /// Whether radiod's record has the band started, or adopted, with no plan change from the
    /// desired plan.
    const fn runs_with_the_desired_plan(self) -> bool {
        match self {
            Self::Started
            | Self::Adopted
            | Self::AdoptedWithBound
            | Self::AdoptedWithNoBound
            | Self::SetFailed
            | Self::SetFailedOnAnEstimate => true,
            Self::Nothing
            | Self::InterfaceCreated
            | Self::StartedWithAnotherPassphrase
            | Self::StartTimedOut => false,
        }
    }

    /// What the core knows after it, with nothing read.
    fn observed(self) -> Observed {
        match self {
            Self::Nothing => Observed::at_start(),
            Self::InterfaceCreated => interfaces_created(GROUND),
            Self::Started => applied(GROUND),
            Self::StartedWithAnotherPassphrase => testing::applied(&Desired::from(
                &testing::assessment(GROUND, OTHER_PASSPHRASE),
            )),
            Self::Adopted => adopted(&ground_with(MESH5_LOWER_GAIN)),
            Self::StartTimedOut => start_timed_out(GROUND),
            Self::AdoptedWithBound => adopted_with(
                GROUND,
                PerBand::new(
                    LevelBoundReading::Read(None),
                    testing::level_bound(testing::INTERFACE, 23),
                ),
            ),
            Self::SetFailed => mesh5_set_failed(applied(GROUND), &ground_with(MESH5_LOWER_GAIN)),
            Self::SetFailedOnAnEstimate => mesh5_set_failed(adopted(GROUND), GROUND),
            Self::AdoptedWithNoBound => adopted_with(
                GROUND,
                PerBand::new(LevelBoundReading::Read(None), LevelBoundReading::Read(None)),
            ),
        }
    }
}

/// The antenna gain that brings `mesh5`'s 22 dBm up to 24 dBm (05 §2.3).
const MESH5_LOWER_GAIN: &str = "[radio.mesh5]\nantenna_gain_dbi = 3.0\n";

/// A TX power set that did not report done: it timed out (ADR-192).
const SET_TIMED_OUT: BandResult = BandResult::Failed {
    at: BandActionKind::SetTxPower,
    error: "command-timeout",
};

/// What the core knows once, after `observed`, each band was read running and joined, and
/// `node_toml`'s plan set `mesh5`'s TX power, which did not report done (ADR-227), with nothing
/// read after it.
#[track_caller]
fn mesh5_set_failed(mut observed: Observed, node_toml: &str) -> Observed {
    let running = Readings {
        unit: RUNNING,
        ..JOINED
    };
    observed.read(PerBand::new(running, running));
    let plan = plan_of(&testing::desired(node_toml), &observed);
    assert!(
        plan.mesh5()
            .actions()
            .iter()
            .any(|action| action.kind() == BandActionKind::SetTxPower),
        "{plan}"
    );
    testing::ran(plan, BandResult::Done, SET_TIMED_OUT).record(&mut observed);
    observed
}

const NO_INTERFACE: Reading<MeshLink> = Reading::Known(MeshLink::NoInterface);
const INACTIVE: Reading<UnitState> = Reading::Known(UnitState::Inactive);
const RUNNING: Reading<UnitState> = Reading::Known(UnitState::Running);
const FAILED: Reading<UnitState> = Reading::Known(UnitState::Failed);

/// ADR-193 item 2 and ADR-196: whenever a band starts, its interface is created where it has
/// none and its TX power set on it right before the start; and no interface is created under a
/// unit that may run a supplicant, which is stopped first (item 4), whatever the record says.
#[rstest]
#[case::a_fresh_node(
    Before::Nothing,
    link_and_unit(NO_INTERFACE, INACTIVE),
    &["create-interface: not-present", "ipv6-off: new-interface"]
)]
#[case::a_fresh_node_its_unit_unread(
    Before::Nothing,
    FRESH,
    &[
        "stop: unit-may-run (unread)",
        "create-interface: not-present",
        "ipv6-off: new-interface",
    ]
)]
#[case::radiod_restarted_across_a_driver_reload(
    Before::Nothing,
    link_and_unit(NO_INTERFACE, RUNNING),
    &[
        "stop: unit-may-run (running)",
        "create-interface: not-present",
        "ipv6-off: new-interface",
    ]
)]
#[case::an_unrecorded_interface(
    Before::Nothing,
    link_and_unit(Reading::Known(testing::JOINED_LINK), RUNNING),
    &[
        "stop: unrecorded",
        "create-interface: after-stop",
        "ipv6-off: new-interface",
    ]
)]
#[case::a_changed_plan(
    Before::StartedWithAnotherPassphrase,
    link_and_unit(Reading::Known(testing::JOINED_LINK), RUNNING),
    &[
        "stop: plan-changed (passphrase)",
        "create-interface: after-stop",
        "ipv6-off: new-interface",
    ]
)]
#[case::a_driver_reload_its_unit_running(
    Before::Started,
    link_and_unit(NO_INTERFACE, RUNNING),
    &[
        "stop: unit-may-run (running)",
        "create-interface: gone",
        "ipv6-off: new-interface",
    ]
)]
// A failed unit runs nothing (ADR-196 item 4).
#[case::a_driver_reload_its_unit_failed(
    Before::Started,
    link_and_unit(NO_INTERFACE, Reading::Known(UnitState::Failed)),
    &["create-interface: gone", "ipv6-off: new-interface"]
)]
#[case::a_driver_reload_its_unit_inactive(
    Before::Started,
    link_and_unit(NO_INTERFACE, INACTIVE),
    &["create-interface: gone", "ipv6-off: new-interface"]
)]
#[case::a_timed_out_start_that_came_up_after_a_driver_reload(
    Before::InterfaceCreated,
    link_and_unit(NO_INTERFACE, RUNNING),
    &[
        "stop: unit-may-run (running)",
        "create-interface: gone",
        "ipv6-off: new-interface",
    ]
)]
#[case::the_interface_radiod_created(
    Before::InterfaceCreated,
    link_and_unit(Reading::Known(MeshLink::NotJoined(testing::INTERFACE)), RUNNING),
    &["ipv6-off: unread"]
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

/// What the shell reads of a band whose link is unread and its unit `unit`: IPv6 on, which would
/// ask for an action on a read link, and its card as the node sets it. An unread link holds no TX
/// power nor `mesh_nolearn`, which only a joined one does.
fn link_unread(unit: Reading<UnitState>) -> Readings {
    Readings {
        link: Reading::Unknown,
        unit,
        ipv6: IPV6_ON,
        ..joined_at(18)
    }
}

/// ADR-217: while its link is unread, a band that should run creates no interface and acts on
/// none, though its readings ask for it. A stop that is due needs no reading of the link, and the
/// card's settings are the wiphy's, so both come; with nothing else to do, its reason is
/// `link-unread`.
#[rstest]
#[case::radiod_applied_nothing(Before::Nothing, link_unread(INACTIVE), LINK_UNREAD)]
#[case::radiod_applied_nothing_its_unit_unread(
    Before::Nothing,
    link_unread(Reading::Unknown),
    &["stop: unit-may-run (unread)"]
)]
#[case::radiod_applied_nothing_its_unit_running(
    Before::Nothing,
    link_unread(RUNNING),
    &["stop: unit-may-run (running)"]
)]
#[case::radiod_created_its_interface(Before::InterfaceCreated, link_unread(RUNNING), LINK_UNREAD)]
#[case::radiod_started_it(Before::Started, link_unread(RUNNING), LINK_UNREAD)]
#[case::radiod_started_it_and_its_unit_stopped(Before::Started, link_unread(FAILED), LINK_UNREAD)]
#[case::radiod_started_it_with_another_plan(
    Before::StartedWithAnotherPassphrase,
    link_unread(RUNNING),
    &["stop: plan-changed (passphrase)"]
)]
#[case::a_stop_and_the_cards_settings(
    Before::Nothing,
    Readings {
        regdomain: Reading::Known(testing::regdomain("DE")),
        coverage: Reading::Known(Coverage::Class(CoverageClass::new(0))),
        ..link_unread(Reading::Unknown)
    },
    &[
        "stop: unit-may-run (unread)",
        "set-regdomain IT: read-back-differs (DE)",
        "set-coverage-class 12: read-back-differs (0)",
    ]
)]
#[case::its_card_reads_other_settings(
    Before::Started,
    Readings {
        regdomain: Reading::Known(testing::regdomain("DE")),
        coverage: Reading::Known(Coverage::Class(CoverageClass::new(0))),
        ..link_unread(RUNNING)
    },
    &["set-regdomain IT: read-back-differs (DE)", "set-coverage-class 12: read-back-differs (0)"]
)]
fn while_its_link_is_unread_a_band_creates_no_interface_and_acts_on_none(
    #[case] before: Before,
    #[case] mesh24: Readings,
    #[case] expected: &[&str],
) {
    let mut observed = before.observed();
    observed.read(PerBand::new(mesh24, JOINED));
    let plan = plan_of(&testing::desired(GROUND), &observed);
    assert_eq!(lines(plan.mesh24()), to_strings(expected));
}

/// What radiod knows at its start once the shell adopted each band running as `node_toml` has it
/// (ADR-191), handing no TX power bounds: the readings of the adoption, each band joined with its
/// unit running.
fn adopted(node_toml: &str) -> Observed {
    adopted_with(
        node_toml,
        PerBand::new(LevelBoundReading::Unread, LevelBoundReading::Unread),
    )
}

/// The same, with what the shell read of the TX power bounds it kept for each band (ADR-226).
fn adopted_with(node_toml: &str, level_bounds: PerBand<LevelBoundReading>) -> Observed {
    let desired = testing::desired(node_toml);
    let running = Readings {
        unit: RUNNING,
        ..JOINED
    };
    let mut observed = Observed::at_start();
    let adoptions = observed.observe(
        Observation::new(PerBand::new(running, running))
            .adopting_mesh24(Adopted::checked(testing::mesh24_plan(&desired).clone()))
            .adopting_mesh5(Adopted::checked(testing::mesh5_plan(&desired).clone()))
            .with_level_bounds(level_bounds),
    );
    assert_eq!(
        adoptions,
        PerBand::new(Some(Adoption::Recorded), Some(Adoption::Recorded))
    );
    observed
}

/// What radiod knows once each band's start on the interface it created, as `node_toml` plans
/// it, did not report done, its TX power set before it: a start that timed out (ADR-192), which
/// may have come up all the same. Each interface is radiod's own, at the level set.
fn start_timed_out(node_toml: &str) -> Observed {
    let desired = testing::desired(node_toml);
    let mut observed = interfaces_created(node_toml);
    observed.read(PerBand::new(
        testing::READY_TO_START,
        testing::READY_TO_START,
    ));
    let timed_out = BandResult::Failed {
        at: BandActionKind::Start,
        error: "command-timeout",
    };
    testing::ran(plan_of(&desired, &observed), timed_out, timed_out).record(&mut observed);
    observed
}

/// ADR-225 item 3: the shell adopts a start that timed out and came up (ADR-191, ADR-192), here
/// after an `/apply` that raised the antenna gain, and the record keeps the level radiod set on
/// its own interface. So while the link is unread the band is stopped for the lower level, though
/// the adopted plan's formula gives that lower level.
#[test]
fn an_adopted_start_that_timed_out_keeps_its_level_and_is_stopped_for_a_lower_one() {
    let lower = testing::desired(&ground_with(HIGHER_GAIN));
    let mut observed = start_timed_out(GROUND);
    let running = Readings {
        unit: RUNNING,
        ..JOINED
    };
    let adoptions = observed.observe(
        Observation::new(PerBand::new(running, running))
            .adopting_mesh24(Adopted::checked(testing::mesh24_plan(&lower).clone())),
    );
    assert_eq!(adoptions, PerBand::new(Some(Adoption::Recorded), None));
    assert_eq!(
        observed.mesh24().applied().as_ref().map(|_| ()),
        Applied::Started {
            plan: (),
            tx_power: StartedLevel::Known(KnownLevel::Set(TxLevel::from_dbm(15)))
        }
    );
    observed.read(PerBand::new(unread_with(RUNNING), JOINED));
    let plan = plan_of(&lower, &observed);
    assert_eq!(
        lines(plan.mesh24()),
        to_strings(&["stop: tx-power-lowered (15 dBm to 13 dBm)"])
    );
}

/// ADR-226: after radiod's restart, the shell adopts a band whose antenna change was written while
/// radiod was down, so the adopted plan's formula gives the new, lower level. The bound its shell
/// kept for the band's interface replaces that estimate, above or below it: one above stops the
/// band while its link is unread. Where the shell keeps bounds and none bounds that interface, or
/// it cannot read them, radiod cannot know the level in force, and the band is stopped (owner
/// decision of 2027-01-01, item 6); not where its unit is read stopped, as nothing transmits. With
/// no bounds handed, as before the shell keeps them, the plan's formula estimates it, as before.
#[rstest]
#[case::a_bound_above_the_new_level(
    testing::level_bound(testing::INTERFACE, 15),
    RUNNING,
    &["stop: tx-power-lowered (15 dBm to 13 dBm)"]
)]
#[case::a_bound_at_the_new_level(
    testing::level_bound(testing::INTERFACE, 13),
    RUNNING,
    LINK_UNREAD
)]
#[case::a_bound_below_the_new_level(
    testing::level_bound(testing::INTERFACE, 12),
    RUNNING,
    LINK_UNREAD
)]
#[case::a_bound_of_another_interface(
    testing::level_bound(REPLACED, 15),
    RUNNING,
    &["stop: tx-power-unknown (not-kept)"]
)]
#[case::no_bound_for_the_band(
    LevelBoundReading::Read(None),
    RUNNING,
    &["stop: tx-power-unknown (not-kept)"]
)]
#[case::bounds_not_readable(
    LevelBoundReading::Failed,
    RUNNING,
    &["stop: tx-power-unknown (unreadable)"]
)]
#[case::its_unit_unread(
    LevelBoundReading::Read(None),
    Reading::Unknown,
    &["stop: tx-power-unknown (not-kept)"]
)]
#[case::its_unit_stopped(LevelBoundReading::Read(None), INACTIVE, LINK_UNREAD)]
#[case::no_bounds_handed(LevelBoundReading::Unread, RUNNING, LINK_UNREAD)]
fn after_a_restart_an_adopted_band_is_stopped_for_a_level_below_its_bound_or_an_unknown_one(
    #[case] kept: LevelBoundReading,
    #[case] unit: Reading<UnitState>,
    #[case] expected: &[&str],
) {
    let lower = ground_with(HIGHER_GAIN);
    let mut observed = adopted_with(&lower, PerBand::new(kept, LevelBoundReading::Unread));
    observed.read(PerBand::new(unread_with(unit), JOINED));
    let plan = plan_of(&testing::desired(&lower), &observed);
    assert_eq!(lines(plan.mesh24()), to_strings(expected));
}

/// ADR-226 item 5, within a run: a start timed out after its set of 15 dBm, and the next
/// attempt's set of 17 dBm, after an `/apply` that raised the level, timed out too, so it may have
/// applied. An adoption of the band takes the higher of radiod's record and its shell's bound, so
/// an `/apply` back to 15 dBm stops it while its link is unread. With no bounds handed, radiod's
/// record alone bounds it at 17 dBm (ADR-227), and it stops too.
#[rstest]
#[case::with_the_bound(
    testing::level_bound(testing::INTERFACE, 17),
    &["stop: tx-power-lowered (17 dBm to 15 dBm)"]
)]
#[case::with_no_bounds_handed(
    LevelBoundReading::Unread,
    &["stop: tx-power-lowered (17 dBm to 15 dBm)"]
)]
fn an_adoption_within_a_run_takes_the_bound_of_a_set_that_timed_out(
    #[case] kept: LevelBoundReading,
    #[case] expected: &[&str],
) {
    let higher = testing::desired(&ground_with(HIGHER_LEVEL));
    let mut observed = start_timed_out(GROUND);
    observed.read(PerBand::new(
        testing::READY_TO_START,
        testing::READY_TO_START,
    ));
    let plan = plan_of(&higher, &observed);
    assert_eq!(
        lines(plan.mesh24()),
        to_strings(&["set-tx-power 17 dBm: before-start", "start: not-started"])
    );
    let timed_out = BandResult::Failed {
        at: BandActionKind::SetTxPower,
        error: "command-timeout",
    };
    testing::ran(plan, timed_out, timed_out).record(&mut observed);
    let running = Readings {
        unit: RUNNING,
        ..JOINED
    };
    let adoptions = observed.observe(
        Observation::new(PerBand::new(running, running))
            .adopting_mesh24(Adopted::checked(testing::mesh24_plan(&higher).clone()))
            .with_level_bounds(PerBand::new(kept, LevelBoundReading::Unread)),
    );
    assert_eq!(adoptions, PerBand::new(Some(Adoption::Recorded), None));
    observed.read(PerBand::new(unread_with(RUNNING), JOINED));
    let plan = plan_of(&testing::desired(GROUND), &observed);
    assert_eq!(lines(plan.mesh24()), to_strings(expected));
}

/// The feeder loss that brings `mesh24`'s 15 dBm up to 17 dBm (05 §2.3).
const HIGHER_LEVEL: &str = "[radio.mesh24]\nfeed_loss_db = 2.0\n";

/// ADR-226 item 4: a record that is not exact (a bound, an unknown level, an estimate) is no level
/// set, so once the link is read an adopted band is set the formula's level once, even where the
/// bound is that level or a read-back after the join shows it (owner decision of 2027-01-01); a
/// read-back at another level sets it too, as for any band.
#[rstest]
#[case::a_bound_at_its_level(
    testing::level_bound(testing::INTERFACE, 15),
    Reading::Unknown,
    &["set-tx-power 15 dBm: not-set"]
)]
#[case::an_unknown_level(
    LevelBoundReading::Read(None),
    Reading::Unknown,
    &["set-tx-power 15 dBm: not-set"]
)]
#[case::an_estimated_level(
    LevelBoundReading::Unread,
    Reading::Unknown,
    &["set-tx-power 15 dBm: not-set"]
)]
#[case::read_back_at_its_level(
    testing::level_bound(testing::INTERFACE, 15),
    Reading::Known(TxLevel::from_dbm(15)),
    &["set-tx-power 15 dBm: not-set"]
)]
#[case::a_bound_above_its_level_read_back_at_it(
    testing::level_bound(testing::INTERFACE, 17),
    Reading::Known(TxLevel::from_dbm(15)),
    &["set-tx-power 15 dBm: not-set"]
)]
#[case::an_unknown_level_read_back_at_its_level(
    LevelBoundReading::Read(None),
    Reading::Known(TxLevel::from_dbm(15)),
    &["set-tx-power 15 dBm: not-set"]
)]
#[case::an_estimated_level_read_back_at_it(
    LevelBoundReading::Unread,
    Reading::Known(TxLevel::from_dbm(15)),
    &["set-tx-power 15 dBm: not-set"]
)]
#[case::an_unknown_level_read_back_at_another(
    LevelBoundReading::Read(None),
    Reading::Known(TxLevel::from_dbm(18)),
    &["set-tx-power 15 dBm: read-back-differs (18 dBm)"]
)]
fn once_its_link_is_read_an_adopted_band_whose_level_is_not_exact_is_set_it_once(
    #[case] kept: LevelBoundReading,
    #[case] read_back: Reading<TxLevel>,
    #[case] expected: &[&str],
) {
    let mut observed = adopted_with(GROUND, PerBand::new(kept, LevelBoundReading::Unread));
    observed.read(PerBand::new(joined_reading_back(read_back), JOINED));
    let plan = plan_of(&testing::desired(GROUND), &observed);
    assert_eq!(lines(plan.mesh24()), to_strings(expected));
}

/// ADR-226: a TX power set names the interface the band's link reading names, the one the start
/// after it takes its proof on, or the one the band runs on: the shell sets the level there alone,
/// and keys its bound by it.
#[rstest]
#[case::before_a_start(Before::InterfaceCreated, testing::READY_TO_START)]
#[case::on_a_running_band(
    Before::Started,
    joined_reading_back(Reading::Known(TxLevel::from_dbm(18)))
)]
fn a_tx_power_set_names_the_bands_interface(#[case] before: Before, #[case] mesh24: Readings) {
    let mut observed = before.observed();
    observed.read(PerBand::new(mesh24, JOINED));
    let plan = plan_of(&testing::desired(GROUND), &observed);
    let set_on: Vec<_> = plan
        .mesh24()
        .actions()
        .iter()
        .filter_map(|action| {
            if let BandAction::SetTxPower { interface, .. } = action {
                Some(*interface)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(set_on, [testing::INTERFACE]);
}

/// ADR-226 item 4 (owner decision of 2027-01-01): an adopted band whose level is unknown, once
/// set, is exact: read back at its level it settles, and a later unread link stops it no more.
#[test]
fn an_unknown_level_set_once_stops_the_band_no_more_at_an_unread_link() {
    let mut observed = adopted_with(
        GROUND,
        PerBand::new(LevelBoundReading::Read(None), LevelBoundReading::Unread),
    );
    let at_its_level = joined_reading_back(Reading::Known(TxLevel::from_dbm(15)));
    observed.read(PerBand::new(unread_with(RUNNING), JOINED));
    let desired = testing::desired(GROUND);
    assert_eq!(
        lines(plan_of(&desired, &observed).mesh24()),
        to_strings(&["stop: tx-power-unknown (not-kept)"])
    );
    observed.read(PerBand::new(at_its_level, JOINED));
    let plan = plan_of(&desired, &observed);
    assert_eq!(
        lines(plan.mesh24()),
        to_strings(&["set-tx-power 15 dBm: not-set"])
    );
    testing::ran(plan, BandResult::Done, BandResult::Done).record(&mut observed);
    observed.read(PerBand::new(at_its_level, JOINED));
    assert_eq!(
        lines(plan_of(&desired, &observed).mesh24()),
        to_strings(&["nothing to do: runs"])
    );
    observed.read(PerBand::new(unread_with(RUNNING), JOINED));
    assert_eq!(
        lines(plan_of(&desired, &observed).mesh24()),
        to_strings(LINK_UNREAD)
    );
}

/// The antenna gain that brings `mesh24`'s 15 dBm down to 14 dBm (05 §2.3).
const GAIN_FOR_14_DBM: &str = "[radio.mesh24]\nantenna_gain_dbi = 6.0\n";

/// ADR-227 (owner decision of 2027-01-01), #987: a running band at 13 dBm is set 15 dBm after an
/// `/apply` that lowered its antenna gain, and the set does not report done. Timed out or refused,
/// it may have applied, as no failure tells one from the other (ADR-192), so the record is at most
/// 15 dBm, and an `/apply` to 14 dBm stops the band while its link is unread. A set that reported
/// done stops it the same, at 15 dBm exactly.
#[rstest]
#[case::its_set_timed_out(SET_TIMED_OUT)]
#[case::its_set_refused(BandResult::Failed {
    at: BandActionKind::SetTxPower,
    error: "tx-power-path-unverified",
})]
#[case::its_set_reported_done(BandResult::Done)]
fn a_running_band_whose_tx_power_set_did_not_report_done_is_stopped_for_a_level_below_it(
    #[case] result: BandResult,
) {
    let mut observed = applied(&ground_with(HIGHER_GAIN));
    let running = Readings {
        unit: RUNNING,
        ..JOINED
    };
    observed.read(PerBand::new(running, running));
    let plan = plan_of(&testing::desired(GROUND), &observed);
    assert_eq!(
        lines(plan.mesh24()),
        to_strings(&["set-tx-power 15 dBm: recorded-differs (13 dBm)"])
    );
    testing::ran(plan, result, BandResult::Done).record(&mut observed);
    observed.read(PerBand::new(unread_with(RUNNING), JOINED));
    let plan = plan_of(&testing::desired(&ground_with(GAIN_FOR_14_DBM)), &observed);
    assert_eq!(
        lines(plan.mesh24()),
        to_strings(&["stop: tx-power-lowered (15 dBm to 14 dBm)"])
    );
}

/// ADR-227 (owner decision of 2027-01-01): an adopted band whose level radiod only estimates, as
/// the shell hands no bounds, is set the formula's level once its link is read (ADR-226 item 4).
/// Where that set does not report done, its level is unknown: while its link is unread, the band
/// is stopped (`tx-power-unknown (set-failed)`); once it is read, the set comes again, and the
/// record is exact when it reports done.
#[test]
fn an_estimated_band_whose_set_did_not_report_done_is_stopped_while_its_level_is_unknown() {
    let desired = testing::desired(GROUND);
    let mut observed = adopted(GROUND);
    let running = joined_reading_back(Reading::Unknown);
    observed.read(PerBand::new(running, JOINED));
    let plan = plan_of(&desired, &observed);
    assert_eq!(
        lines(plan.mesh24()),
        to_strings(&["set-tx-power 15 dBm: not-set"])
    );
    testing::ran(plan, SET_TIMED_OUT, BandResult::Done).record(&mut observed);
    assert_eq!(
        observed.mesh24().applied().as_ref().map(|_| ()),
        Applied::Started {
            plan: (),
            tx_power: StartedLevel::Unknown(LevelUnknown::SetFailed)
        }
    );
    observed.read(PerBand::new(unread_with(RUNNING), JOINED));
    assert_eq!(
        lines(plan_of(&desired, &observed).mesh24()),
        to_strings(&["stop: tx-power-unknown (set-failed)"])
    );
    observed.read(PerBand::new(running, JOINED));
    let plan = plan_of(&desired, &observed);
    assert_eq!(
        lines(plan.mesh24()),
        to_strings(&["set-tx-power 15 dBm: not-set"])
    );
    testing::ran_all(plan).record(&mut observed);
    assert_eq!(
        observed.mesh24().applied().as_ref().map(|_| ()),
        Applied::Started {
            plan: (),
            tx_power: StartedLevel::Known(KnownLevel::Set(TxLevel::from_dbm(15)))
        }
    );
}

/// What the shell reads of a band that runs joined on a 23 dBm card, its TX power read back as
/// `read_back`.
const fn joined_reading_back(read_back: Reading<TxLevel>) -> Readings {
    Readings {
        link: Reading::Known(testing::joined(read_back, Reading::Unknown)),
        card_max: Reading::Known(TxLevel::from_dbm(23)),
        unit: RUNNING,
        ..Readings::UNKNOWN
    }
}

/// ADR-226 item 4: the set an adopted band's bound leads to makes its record exact.
#[test]
fn a_set_after_an_adoption_at_a_bound_makes_the_record_exact() {
    let mut observed = adopted_with(
        GROUND,
        PerBand::new(
            testing::level_bound(testing::INTERFACE, 15),
            LevelBoundReading::Unread,
        ),
    );
    observed.read(PerBand::new(joined_reading_back(Reading::Unknown), JOINED));
    let plan = plan_of(&testing::desired(GROUND), &observed);
    testing::ran(plan, BandResult::Done, BandResult::Done).record(&mut observed);
    assert_eq!(
        observed.mesh24().applied().as_ref().map(|_| ()),
        Applied::Started {
            plan: (),
            tx_power: StartedLevel::Known(KnownLevel::Set(TxLevel::from_dbm(15)))
        }
    );
}

/// ADR-193 item 2: the level radiod recorded on the interface of a start that did not report done
/// (ADR-225 item 3) never lets the next start skip its set, though it is the formula's level.
#[test]
fn a_start_after_one_that_timed_out_sets_its_tx_power_again() {
    let mut observed = start_timed_out(GROUND);
    assert_eq!(
        observed.mesh24().applied().as_ref().map(|_| ()),
        Applied::InterfaceCreated {
            tx_power: Some(KnownLevel::Set(TxLevel::from_dbm(15)))
        }
    );
    observed.read(PerBand::new(
        testing::READY_TO_START,
        testing::READY_TO_START,
    ));
    let plan = plan_of(&testing::desired(GROUND), &observed);
    assert_eq!(
        lines(plan.mesh24()),
        to_strings(&["set-tx-power 15 dBm: before-start", "start: not-started"])
    );
}

/// What the shell reads of a band whose link is unread and its unit `unit`, nothing else.
const fn unread_with(unit: Reading<UnitState>) -> Readings {
    link_and_unit(Reading::Unknown, unit)
}

/// The antenna gain that brings `mesh24`'s 15 dBm down to 13 dBm (05 §2.3).
const HIGHER_GAIN: &str = "[radio.mesh24]\nantenna_gain_dbi = 7.0\n";

/// ADR-225 item 3 (owner decision of 2027-01-01): a running band whose link is unread cannot be
/// set a lower TX power, so where the formula's level falls below the level in force, as after an
/// `/apply` that raises the antenna gain (05 §5.3), it is stopped through its unit, and starts
/// again at the new level, set before the join, once its link is read (ADR-193). The level in
/// force is the one radiod set last on the band's interface, before a start that timed out too,
/// or, on a band the shell adopted on an interface radiod did not set a level on, the formula's
/// level of the plan it was adopted with. A card's maximum read below it stops the band too, the
/// safe direction. An equal or higher level stops nothing, and nor does a lower one where the unit
/// is read stopped: nothing transmits. With the card's maximum unread, the formula gives 15 dBm.
#[rstest]
#[case::a_lower_level(
    Before::Started,
    HIGHER_GAIN,
    unread_with(RUNNING),
    &["stop: tx-power-lowered (15 dBm to 13 dBm)"]
)]
#[case::a_lower_level_its_unit_unread(
    Before::Started,
    HIGHER_GAIN,
    unread_with(Reading::Unknown),
    &["stop: tx-power-lowered (15 dBm to 13 dBm)"]
)]
#[case::a_lower_level_its_unit_stopped(
    Before::Started,
    HIGHER_GAIN,
    unread_with(INACTIVE),
    LINK_UNREAD
)]
#[case::the_same_level(Before::Started, "", unread_with(RUNNING), LINK_UNREAD)]
#[case::a_higher_level(Before::Started, HIGHER_LEVEL, unread_with(RUNNING), LINK_UNREAD)]
#[case::a_lower_card_maximum(
    Before::Started,
    "",
    Readings { card_max: Reading::Known(TxLevel::from_dbm(12)), ..unread_with(RUNNING) },
    &["stop: tx-power-lowered (15 dBm to 12 dBm)"]
)]
#[case::an_adopted_band_at_a_lower_level(
    Before::Adopted,
    HIGHER_GAIN,
    unread_with(RUNNING),
    &["stop: tx-power-lowered (15 dBm to 13 dBm)"]
)]
#[case::an_adopted_band_at_the_same_level(Before::Adopted, "", unread_with(RUNNING), LINK_UNREAD)]
#[case::a_start_that_timed_out_and_came_up(
    Before::StartTimedOut,
    HIGHER_GAIN,
    unread_with(RUNNING),
    &["stop: tx-power-lowered (15 dBm to 13 dBm)"]
)]
fn a_running_band_whose_link_is_unread_is_stopped_for_a_lower_tx_power_alone(
    #[case] before: Before,
    #[case] radio: &str,
    #[case] mesh24: Readings,
    #[case] expected: &[&str],
) {
    let mut observed = before.observed();
    observed.read(PerBand::new(mesh24, JOINED));
    let plan = plan_of(&testing::desired(&ground_with(radio)), &observed);
    assert_eq!(lines(plan.mesh24()), to_strings(expected));
}

/// What must hold of a band's actions in every state the core can be in (ADR-180 item 9, ADR-193,
/// ADR-196, ADR-210, ADR-217, ADR-226): every start right after the TX power for it, on the
/// interface it starts on, where the formula gives one; every TX power on the interface the link
/// reading names; no TX power for a start that does not follow; no start unless IPv6 is read off on the
/// band's interface, with the proof of that reading; no `ipv6-off` in a plan with a start; every
/// interface's creation right before IPv6 off on it; a creation for no interface (`not-present`)
/// only on a link read with none; no creation unless the unit is read stopped (`inactive` or
/// `failed`) or a stop comes before it; no `mesh_nolearn` but on a band read joined, in a plan
/// that neither stops nor starts it; no coverage class on a card read without one, read
/// `Unverified` or not read, and the node's on a card read with another; a band whose verdict is
/// down never ends a plan with its unit possibly running (read running, or unread), and settles
/// once it is read stopped with no interface read and nothing recorded, with no action but the
/// stop; on an unread link, no creation nor any action after one (`ipv6-off`, the TX power, the
/// start, `mesh_nolearn`), a band left nothing else to do settled `link-unread`, and no stop held
/// back: one where the unit may run and radiod has no record of the band, or its plan changed
/// (ADR-217); `link-unread` on no other band; and a band that should run never settles with its
/// unit read `inactive` or `failed` but while its link is unread: it starts, or turns IPv6 off on
/// the interface it starts on next. Generated over every record, link, unit state, card maximum,
/// IPv6 state, coverage-class reading and verdict of `mesh5`, a joined link with each TX power and
/// `mesh_nolearn` reading.
#[test]
fn in_every_state_a_start_follows_its_tx_power_and_no_interface_is_created_under_a_unit_that_may_run()
 {
    // Run: `GROUND`; down: its mounting unset (05 §5.4).
    let verdicts = [GROUND, UNSET];
    let mut cases = 0_u32;
    for before in Before::ALL {
        for readings in every_reading() {
            for node_toml in verdicts {
                let mut observed = before.observed();
                observed.read(PerBand::new(Readings::UNKNOWN, readings));
                let desired = testing::desired(node_toml);
                let plan = plan_of(&desired, &observed);
                assert_invariants(before, &observed, &desired, &plan, node_toml);
                cases = cases.saturating_add(1);
            }
        }
    }
    // Every combination: 10 records × 12 links (unread, none, not joined, and joined with each of 3
    // TX power and 3 `mesh_nolearn` readings, which only a joined link holds) × 4 unit states × 3
    // card maxima × 5 IPv6 readings (of the band's interface, or of the one a driver reload
    // replaced) × 5 coverage-class readings × 2 verdicts.
    assert_eq!(cases, 72_000);
}

/// The reference node's coverage class with `GROUND`: its 5000 m `mesh24` distance (04 §4.2).
const GROUND_COVERAGE: CoverageClass = CoverageClass::new(12);

/// Every combination of the readings the generated test varies.
fn every_reading() -> Vec<Readings> {
    // `mesh5`'s 22 dBm, and another level.
    let levels = [
        Reading::Unknown,
        Reading::Known(TxLevel::from_dbm(22)),
        Reading::Known(TxLevel::from_dbm(18)),
    ];
    let nolearn = [
        Reading::Unknown,
        Reading::Known(MeshNolearn::On),
        Reading::Known(MeshNolearn::Off),
    ];
    let joined = levels
        .into_iter()
        .flat_map(|tx_power| nolearn.map(|nolearn| Reading::Known(joined(tx_power, nolearn))));
    let links: Vec<_> = [
        Reading::Unknown,
        NO_INTERFACE,
        Reading::Known(MeshLink::NotJoined(testing::INTERFACE)),
    ]
    .into_iter()
    .chain(joined)
    .collect();
    let units: Vec<_> = [Reading::Unknown]
        .into_iter()
        .chain(UnitState::VARIANTS.iter().copied().map(Reading::Known))
        .collect();
    // Above `mesh5`'s 22 dBm, and below it: a formula's level lower than the one radiod set.
    let card_maxima = [
        Reading::Unknown,
        Reading::Known(TxLevel::from_dbm(23)),
        Reading::Known(TxLevel::from_dbm(20)),
    ];
    let ipv6 = [
        Reading::Unknown,
        IPV6_ON,
        IPV6_OFF,
        Reading::Known(Ipv6::On(REPLACED)),
        Reading::Known(Ipv6::Off(REPLACED)),
    ];
    let coverage = [
        Reading::Unknown,
        Reading::Known(Coverage::Class(GROUND_COVERAGE)),
        Reading::Known(Coverage::Class(CoverageClass::new(0))),
        Reading::Known(Coverage::Unsupported),
        Reading::Known(Coverage::Unverified),
    ];
    let mut every = Vec::new();
    for &link in &links {
        for &unit in &units {
            for card_max in card_maxima {
                for ipv6 in ipv6 {
                    for coverage in coverage {
                        every.push(Readings {
                            link,
                            card_max,
                            unit,
                            ipv6,
                            coverage,
                            ..Readings::UNKNOWN
                        });
                    }
                }
            }
        }
    }
    every
}

/// The invariants of the generated test above, on `mesh5`'s steps in `plan`, the plan of
/// `desired` over `observed`, which radiod's record `before` left.
#[track_caller]
fn assert_invariants(
    before: Before,
    observed: &Observed,
    desired: &Desired,
    plan: &Plan,
    node_toml: &str,
) {
    let readings = *observed.mesh5().readings();
    let case = format!("{before:?}, {readings:?}, {node_toml:?}:\n{plan}");
    let level = match desired.mesh5() {
        BandVerdict::Run(run) => {
            desired_tx_power(run.tx_ceiling(), readings.card_max).map(|power| power.level())
        }
        BandVerdict::Down(_) => None,
    };
    let gives_level = level.is_some();
    let actions = plan.mesh5().actions();
    let unit_stopped = readings.unit_is_stopped();
    let link_unread = readings.link == Reading::Unknown;
    let has = |kind| actions.iter().any(|action| action.kind() == kind);
    if matches!(plan.mesh5(), BandSteps::Settled(Settled::LinkUnread)) {
        assert!(
            link_unread && matches!(desired.mesh5(), BandVerdict::Run(_)),
            "link-unread only on a band that should run, its link unread: {case}"
        );
    }
    match desired.mesh5() {
        BandVerdict::Down(_) => {
            assert!(
                unit_stopped || has(BandActionKind::Stop),
                "a down band's unit possibly running: {case}"
            );
            assert!(
                actions
                    .iter()
                    .all(|action| action.kind() == BandActionKind::Stop),
                "a down band gets nothing but its stop: {case}"
            );
            if matches!(before, Before::Nothing) && !readings.has_interface() && unit_stopped {
                assert!(
                    matches!(plan.mesh5(), BandSteps::Settled(_)),
                    "a down band, its unit stopped, settles: {case}"
                );
            }
        }
        BandVerdict::Run(_) => {
            assert!(
                !unit_stopped
                    || link_unread
                    || has(BandActionKind::Start)
                    || has(BandActionKind::Ipv6Off),
                "a band that should run, its unit stopped and its link read, neither started nor \
                 on its way: {case}"
            );
            assert_eq!(
                has(BandActionKind::SetCoverageClass),
                readings.coverage == Reading::Known(Coverage::Class(CoverageClass::new(0))),
                "the coverage class set where, and only where, the card reads another: {case}"
            );
            if link_unread {
                assert_link_unread(observed, desired, level, plan.mesh5(), &case);
            }
            assert_joined_readings(before, readings, level, actions, &case);
        }
    }
    assert!(
        !(has(BandActionKind::Ipv6Off) && has(BandActionKind::Start)),
        "ipv6-off and a start in one plan: {case}"
    );
    if has(BandActionKind::SetMeshNolearn) {
        assert!(
            matches!(
                readings.link,
                Reading::Known(MeshLink::Joined(Joined {
                    nolearn: Reading::Known(MeshNolearn::Off),
                    ..
                }))
            ) && !has(BandActionKind::Stop)
                && !has(BandActionKind::Start),
            "mesh_nolearn only on a band read joined, which the plan neither stops nor starts: {case}"
        );
    }
    assert_each_action(actions, readings, gives_level, &case);
}

/// The invariants of the generated test on the readings only a joined link holds (ADR-193 item 1,
/// ADR-210), both ways, on a band that should run, its record `before` and the formula's `level`:
/// a TX power is set for its read-back only where the link is joined with the card's maximum
/// read, and the level read differs from the formula's; where a band that runs reads such a
/// level, it is set; and `mesh_nolearn` is set where, and only where, a joined band that runs
/// reads it off. A band radiod started, or the shell adopted, with the desired plan runs where its
/// unit is not read stopped and its link is read joined, which every use of `runs` here requires.
#[track_caller]
fn assert_joined_readings<P>(
    before: Before,
    readings: Readings,
    level: Option<TxLevel>,
    actions: &[BandAction<P>],
    case: &str,
) {
    let joined = match readings.link {
        Reading::Known(MeshLink::Joined(joined)) => Some(joined),
        Reading::Known(MeshLink::NoInterface | MeshLink::NotJoined(_)) | Reading::Unknown => None,
    };
    let read_back = match (readings.card_max, joined) {
        (
            Reading::Known(_),
            Some(Joined {
                tx_power: Reading::Known(read),
                ..
            }),
        ) => Some(read),
        (Reading::Known(_) | Reading::Unknown, Some(_) | None) => None,
    };
    for action in actions {
        if let BandAction::SetTxPower {
            reason: TxPowerReason::ReadBack(read),
            ..
        } = action
        {
            assert!(
                read_back == Some(*read) && level != Some(*read),
                "a read-back reason only for a joined level that differs, the card's maximum \
                 read: {case}"
            );
        }
    }
    let runs = before.runs_with_the_desired_plan() && !readings.unit_is_stopped();
    if runs
        && let Some(read) = read_back
        && level != Some(read)
    {
        assert!(
            actions.iter().any(|action| matches!(
                action,
                BandAction::SetTxPower {
                    reason: TxPowerReason::ReadBack(set),
                    ..
                } if *set == read
            )),
            "a joined level that differs is set again: {case}"
        );
    }
    let nolearn_off = matches!(
        joined,
        Some(Joined {
            nolearn: Reading::Known(MeshNolearn::Off),
            ..
        })
    );
    assert_eq!(
        actions
            .iter()
            .any(|action| action.kind() == BandActionKind::SetMeshNolearn),
        runs && nolearn_off,
        "mesh_nolearn set where, and only where, a joined band that runs reads it off: {case}"
    );
}

/// The kinds of a band's `actions` that set its card, in their order.
fn card_settings<P>(actions: &[BandAction<P>]) -> Vec<BandActionKind> {
    actions
        .iter()
        .map(BandAction::kind)
        .filter(|&kind| {
            matches!(
                kind,
                BandActionKind::SetRegdomain | BandActionKind::SetCoverageClass
            )
        })
        .collect()
}

/// The invariants of the generated test on `mesh5`'s `steps`, a band that should run whose link
/// is unread in `observed`, the formula's level `level` (ADR-225). No creation, nor any action
/// after one in the run order (ADR-217 item 1); `link-unread` where nothing else is left. Measured
/// against the plans of the same state with each link the shell could have read: a stop exactly
/// where each of them has one, as an unread link holds back none and adds none, but where the
/// formula's level is below the one radiod set on a band whose unit may run, which is stopped for
/// it; and the card's settings as in each of them.
#[track_caller]
fn assert_link_unread<P>(
    observed: &Observed,
    desired: &Desired,
    level: Option<TxLevel>,
    steps: &BandSteps<P>,
    case: &str,
) {
    let actions = steps.actions();
    let has = |kind| actions.iter().any(|action| action.kind() == kind);
    let after_a_creation = BandActionKind::VARIANTS
        .iter()
        .copied()
        .skip_while(|&kind| kind != BandActionKind::CreateInterface);
    for waits in after_a_creation {
        assert!(!has(waits), "no {waits} on an unread link: {case}");
    }
    assert_eq!(
        matches!(steps, BandSteps::Settled(Settled::LinkUnread)),
        actions.is_empty(),
        "link-unread where an unread link leaves nothing else: {case}"
    );
    let readings = *observed.mesh5().readings();
    let read_links = [
        NO_INTERFACE,
        Reading::Known(MeshLink::NotJoined(testing::INTERFACE)),
        Reading::Known(testing::JOINED_LINK),
    ]
    .map(|link| {
        let mut read = observed.clone();
        read.read(PerBand::new(
            *observed.mesh24().readings(),
            Readings { link, ..readings },
        ));
        plan_of(desired, &read)
    });
    let each_read_link_stops = read_links.iter().all(|plan| {
        plan.mesh5()
            .actions()
            .iter()
            .any(|action| action.kind() == BandActionKind::Stop)
    });
    // The level in force (ADR-225 item 3, ADR-226): the one radiod set, or the bound an adoption
    // recorded; on a band the shell adopted handing no bounds, the formula's level of the plan it
    // was adopted with; `Err` where radiod cannot know it.
    let in_force = match observed.mesh5().applied() {
        Applied::Started { plan, tx_power } => match *tx_power {
            StartedLevel::Known(known) => Some(Ok(known.ceiling())),
            StartedLevel::Estimated => desired_tx_power(plan.tx_ceiling(), readings.card_max)
                .map(|power| Ok(power.level())),
            StartedLevel::Unknown(why) => Some(Err(why)),
        },
        Applied::InterfaceCreated { tx_power } => tx_power.map(|known| Ok(known.ceiling())),
        Applied::Stopped => None,
    };
    let may_run = !readings.unit_is_stopped();
    let lowered = may_run
        && matches!((in_force, level), (Some(Ok(in_force)), Some(level)) if level < in_force);
    let unknown = may_run && matches!(in_force, Some(Err(_)));
    assert_eq!(
        has(BandActionKind::Stop),
        each_read_link_stops || lowered || unknown,
        "a stop exactly where each reading of the link has one, or the formula's level is below \
         the one in force, or that is unknown, on a band whose unit may run: {case}"
    );
    for action in actions {
        if let BandAction::Stop {
            reason: StopReason::TxPowerLowered(drop),
        } = action
        {
            assert!(
                lowered && in_force == Some(Ok(drop.from())) && level == Some(drop.to()),
                "a stop for a lower TX power only for the formula's level below the one in force: \
                 {case}"
            );
        }
        if let BandAction::Stop {
            reason: StopReason::TxPowerUnknown(why),
        } = action
        {
            assert!(
                unknown && in_force == Some(Err(*why)),
                "a stop for an unknown TX power only where radiod cannot know it: {case}"
            );
        }
    }
    for plan in &read_links {
        assert_eq!(
            card_settings(actions),
            card_settings(plan.mesh5().actions()),
            "the card's settings as with the link read: {case}"
        );
    }
}

/// The invariants of the generated test on each of a band's `actions`, in their order.
#[track_caller]
fn assert_each_action<P>(
    actions: &[BandAction<P>],
    readings: Readings,
    gives_level: bool,
    case: &str,
) {
    let unit_stopped = readings.unit_is_stopped();
    for (i, action) in actions.iter().enumerate() {
        let previous = i.checked_sub(1).and_then(|i| actions.get(i));
        let next = actions.get(i.saturating_add(1));
        let before_it = |kind| actions[..i].iter().any(|a| a.kind() == kind);
        match action {
            BandAction::Start { ipv6_off, .. } => {
                let interface = ipv6_off.interface();
                if gives_level {
                    assert!(
                        matches!(
                            previous,
                            Some(BandAction::SetTxPower {
                                interface: set_on,
                                reason: TxPowerReason::BeforeStart,
                                ..
                            }) if *set_on == interface
                        ),
                        "a start right after its TX power, on the interface it starts on: {case}"
                    );
                }
                assert!(
                    readings.ipv6 == Reading::Known(Ipv6::Off(interface))
                        && matches!(
                            readings.link,
                            Reading::Known(
                                MeshLink::NotJoined(link)
                                    | MeshLink::Joined(Joined { interface: link, .. })
                            )
                                if link == interface
                        ),
                    "a start only with the proof of IPv6 read off on the interface it has: {case}"
                );
            }
            BandAction::SetTxPower {
                interface, reason, ..
            } => {
                assert!(
                    matches!(
                        readings.link,
                        Reading::Known(
                            MeshLink::NotJoined(link)
                                | MeshLink::Joined(Joined { interface: link, .. })
                        )
                            if link == *interface
                    ),
                    "a TX power only on the interface the link reading names: {case}"
                );
                if matches!(reason, TxPowerReason::BeforeStart) {
                    assert!(
                        matches!(next, Some(BandAction::Start { .. })),
                        "a TX power before a start: {case}"
                    );
                }
            }
            BandAction::CreateInterface { reason } => {
                assert!(
                    matches!(next, Some(BandAction::Ipv6Off { .. })),
                    "IPv6 off right after the interface: {case}"
                );
                assert!(
                    readings.link != Reading::Unknown,
                    "no interface created on an unread link: {case}"
                );
                if *reason == CreateInterfaceReason::NotPresent {
                    assert_eq!(
                        readings.link, NO_INTERFACE,
                        "not-present only on a link read with no interface: {case}"
                    );
                }
                assert!(
                    unit_stopped || before_it(BandActionKind::Stop),
                    "no interface under a unit that may run: {case}"
                );
            }
            BandAction::Stop { .. }
            | BandAction::SetRegdomain { .. }
            | BandAction::SetCoverageClass { .. }
            | BandAction::Ipv6Off { .. }
            | BandAction::SetMeshNolearn { .. } => {}
        }
    }
}

/// What radiod applied once its first plan ran, on each band read [`FRESH`]: each band's interface
/// created, with IPv6 written off on it, and the band not started yet (ADR-180 item 9).
fn interfaces_created(node_toml: &str) -> Observed {
    let mut observed = testing::read_at_start(testing::fresh());
    let plan = plan_of(&testing::desired(node_toml), &observed);
    testing::ran_all(plan).record(&mut observed);
    observed
}

/// ADR-196: an interface radiod created is its own, so the band starts on it without a stop or a
/// new interface, unless it is gone, once its link is read (ADR-217); a band its verdict keeps
/// down has it removed.
#[rstest]
#[case::the_interface_unread(GROUND, Band::Mesh24, Readings::UNKNOWN, LINK_UNREAD)]
#[case::the_interface_read(
    GROUND,
    Band::Mesh24,
    Readings { link: Reading::Known(MeshLink::NotJoined(testing::INTERFACE)), ..Readings::UNKNOWN },
    &["ipv6-off: unread"]
)]
#[case::the_interface_read_with_ipv6_off(
    GROUND,
    Band::Mesh24,
    Readings {
        link: Reading::Known(MeshLink::NotJoined(testing::INTERFACE)),
        ipv6: IPV6_OFF,
        ..Readings::UNKNOWN
    },
    &["set-tx-power 15 dBm: before-start", "start: not-started"]
)]
#[case::the_interface_read_with_ipv6_on(
    GROUND,
    Band::Mesh24,
    Readings {
        link: Reading::Known(MeshLink::NotJoined(testing::INTERFACE)),
        ipv6: IPV6_ON,
        ..Readings::UNKNOWN
    },
    &["ipv6-off: read-on"]
)]
// A reading of the interface a driver reload replaced says nothing of the one the band has now.
#[case::ipv6_read_off_on_another_interface(
    GROUND,
    Band::Mesh24,
    Readings {
        link: Reading::Known(MeshLink::NotJoined(testing::INTERFACE)),
        ipv6: Reading::Known(Ipv6::Off(REPLACED)),
        ..Readings::UNKNOWN
    },
    &["ipv6-off: unread"]
)]
#[case::ipv6_read_off_with_the_interface_unread(
    GROUND,
    Band::Mesh24,
    Readings { ipv6: IPV6_OFF, ..Readings::UNKNOWN },
    LINK_UNREAD
)]
#[case::the_interface_gone(
    GROUND,
    Band::Mesh24,
    link_and_unit(NO_INTERFACE, INACTIVE),
    &["create-interface: gone", "ipv6-off: new-interface"]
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
        Applied::InterfaceCreated { tx_power: None }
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
/// started again on its interface, its TX power first (retried at the next trigger, ADR-189), once
/// its link is read (ADR-217); a band whose verdict is down is stopped while its unit may run
/// (read running, or unread: it outlives radiod's restarts), and counted down once it is read
/// stopped.
#[rstest]
#[case::its_unit_inactive(
    GROUND,
    Before::Started,
    link_and_unit(Reading::Known(testing::JOINED_LINK), INACTIVE),
    &["ipv6-off: unread"]
)]
#[case::its_unit_failed_its_interface_unread(
    GROUND,
    Before::Started,
    link_and_unit(Reading::Unknown, Reading::Known(UnitState::Failed)),
    LINK_UNREAD
)]
#[case::its_unit_running(
    GROUND,
    Before::Started,
    link_and_unit(Reading::Known(testing::JOINED_LINK), RUNNING),
    RUNS
)]
#[case::its_unit_unread(
    GROUND,
    Before::Started,
    link_and_unit(Reading::Known(testing::JOINED_LINK), Reading::Unknown),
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
            coverage: Reading::Known(Coverage::Class(CoverageClass::new(0))),
            ..joined_at(15)
        },
        joined_at(22),
    );
    assert_snapshot!(this_plan_and_the_next(&desired, observed, |_| {
        testing::READY_TO_START
    }));
}

/// The plan of `desired` over `observed`, and the one after it once the shell ran it and read
/// `then` of each band's readings before: where a band starts a trigger after IPv6 is written off
/// on its new interface (ADR-180 item 9), the two hold its actions in their order.
fn this_plan_and_the_next(
    desired: &Desired,
    mut observed: Observed,
    then: impl Fn(Readings) -> Readings,
) -> String {
    let first = plan_of(desired, &observed);
    let shown = first.to_string();
    let before = PerBand::new(*observed.mesh24().readings(), *observed.mesh5().readings());
    testing::ran_all(first).record(&mut observed);
    observed.read(before.map(then));
    let next = plan_of(desired, &observed);
    format!("{shown}then, IPv6 read off:\n{next}")
}

#[test]
fn a_fresh_node_in_the_wrong_regdomain_sets_it_before_it_starts_its_bands() {
    let mut observed = Observed::at_start();
    let readings = Readings {
        link: Reading::Known(MeshLink::NoInterface),
        card_max: Reading::Known(TxLevel::from_dbm(20)),
        regdomain: Reading::Known(testing::regdomain("US")),
        unit: Reading::Known(UnitState::Inactive),
        ..Readings::UNKNOWN
    };
    observed.read(PerBand::new(readings, readings));
    // mesh5's 22 dBm is above the card's 20 dBm.
    assert_snapshot!(this_plan_and_the_next(
        &testing::desired(GROUND),
        observed,
        |before| Readings {
            link: Reading::Known(MeshLink::NotJoined(testing::INTERFACE)),
            regdomain: Reading::Known(testing::regdomain("IT")),
            ipv6: IPV6_OFF,
            ..before
        }
    ));
}

/// A start carries the validator's plan with its proofs (ADR-115 item 3) and the proof that IPv6
/// is read off on the band's interface, minted from that reading (ADR-180 item 9).
#[test]
fn a_start_carries_the_validators_own_plan_and_its_proofs() {
    let assessment = testing::assessment(GROUND, PASSPHRASE);
    let mut observed = interfaces_created(GROUND);
    observed.read(PerBand::new(
        testing::READY_TO_START,
        testing::READY_TO_START,
    ));
    let plan = plan_of(&Desired::from(&assessment), &observed);
    let (
        Some(BandAction::Start {
            plan: mesh24,
            ipv6_off: mesh24_ipv6_off,
            ..
        }),
        Some(BandAction::Start {
            plan: mesh5,
            ipv6_off: mesh5_ipv6_off,
            ..
        }),
    ) = (
        plan.mesh24().actions().last(),
        plan.mesh5().actions().last(),
    )
    else {
        panic!("both bands start: {plan}")
    };
    assert_eq!(
        (mesh24_ipv6_off.interface(), mesh5_ipv6_off.interface()),
        (testing::INTERFACE, testing::INTERFACE)
    );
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

#[test]
fn the_kinds_of_actions_are_listed_in_the_order_a_band_runs_them() {
    let power = testing::mesh24_plan(&testing::desired(GROUND))
        .tx_ceiling()
        .without_card_max()
        .expect("the formula's level without the card's maximum");
    let every_action = in_order(
        Some(StopReason::Unrecorded),
        Some((
            testing::regdomain("DE"),
            RegdomainReason::ReadBack(testing::regdomain("US")),
        )),
        Some((
            CoverageClass::new(12),
            CoverageClassReason::ReadBack(CoverageClass::new(0)),
        )),
        Some(CreateInterfaceReason::AfterStop),
        Some(Ipv6OffReason::NewInterface),
        Some((power, testing::INTERFACE, TxPowerReason::BeforeStart)),
        Some((
            (),
            testing::READY_TO_START.ipv6_off().expect("IPv6 read off"),
            StartReason::NotStarted,
        )),
        Some(MeshNolearnReason::ReadOff),
    );
    let kinds: Vec<_> = every_action.iter().map(BandAction::kind).collect();
    assert_eq!(kinds, BandActionKind::VARIANTS);
}
