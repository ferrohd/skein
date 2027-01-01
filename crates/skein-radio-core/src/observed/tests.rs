// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of radiod's record: how a run's actions, in their order, change it (ADR-193: the TX power
//! before the start; ADR-196: the interface before the TX power). The plans are labels, as the
//! record keeps a plan without reading it.

use rstest::rstest;
use skein_common::radio::TxLevel;
use skein_config::tx_power::TxPower;

use super::*;
use crate::plan::{CreateInterfaceReason, RegdomainReason, StartReason, StopReason};
use crate::testing::{self, GROUND};

/// An action of a test run.
#[derive(Debug, Clone, Copy)]
enum Act {
    Stop,
    Regdomain,
    CreateInterface,
    /// The TX power at this level, before the band's start in the same plan.
    PowerBeforeStart(u8),
    /// The TX power of a running band at this level, which radiod has no record of setting.
    PowerNotSet(u8),
    /// The TX power of a running band at `set`, whose driver reads back `read`.
    PowerReadBack {
        set: u8,
        read: u8,
    },
    /// The start with this plan.
    Start(&'static str),
}

/// The formula's power on the test node's `mesh24` (15 dBm with the default antenna) with a card
/// whose maximum is `dbm`, for a level at most 15 dBm.
#[track_caller]
fn power(dbm: u8) -> TxPower {
    let desired = testing::desired(GROUND);
    let power = testing::mesh24_plan(&desired)
        .tx_ceiling()
        .with_card_max(TxLevel::from_dbm(dbm));
    assert_eq!(power.level(), TxLevel::from_dbm(dbm), "at most 15 dBm");
    power
}

fn action(act: Act) -> BandAction<&'static str> {
    match act {
        Act::Stop => BandAction::Stop {
            reason: StopReason::Unrecorded,
        },
        Act::CreateInterface => BandAction::CreateInterface {
            reason: CreateInterfaceReason::NotPresent,
        },
        Act::Regdomain => BandAction::SetRegdomain {
            regdomain: testing::regdomain("IT"),
            reason: RegdomainReason::ReadBack(testing::regdomain("DE")),
        },
        Act::PowerBeforeStart(dbm) => BandAction::SetTxPower {
            power: power(dbm),
            interface: testing::INTERFACE,
            reason: TxPowerReason::BeforeStart,
        },
        Act::PowerNotSet(dbm) => BandAction::SetTxPower {
            power: power(dbm),
            interface: testing::INTERFACE,
            reason: TxPowerReason::NotSet,
        },
        Act::PowerReadBack { set, read } => BandAction::SetTxPower {
            power: power(set),
            interface: testing::INTERFACE,
            reason: TxPowerReason::ReadBack(TxLevel::from_dbm(read)),
        },
        Act::Start(plan) => BandAction::Start {
            plan,
            ipv6_off: Ipv6Off::read(testing::INTERFACE),
            reason: StartReason::NotStarted,
        },
    }
}

/// radiod created the band's interface and set this TX power on it, but did not start it.
const fn interface_created(dbm: Option<u8>) -> Applied<&'static str> {
    Applied::InterfaceCreated {
        tx_power: match dbm {
            Some(dbm) => Some(KnownLevel::Set(TxLevel::from_dbm(dbm))),
            None => None,
        },
    }
}

/// radiod started the band with `plan`, and set this TX power since; with none, the plan's
/// formula estimates it.
const fn started(plan: &'static str, dbm: Option<u8>) -> Applied<&'static str> {
    started_at(
        plan,
        match dbm {
            Some(dbm) => StartedLevel::Known(KnownLevel::Set(TxLevel::from_dbm(dbm))),
            None => StartedLevel::Estimated,
        },
    )
}

/// radiod started or adopted the band with `plan`, knowing this of its TX power.
const fn started_at(plan: &'static str, tx_power: StartedLevel) -> Applied<&'static str> {
    Applied::Started { plan, tx_power }
}

/// A band adopted with `plan`, at most at `dbm` as its shell's bound says.
const fn adopted_at_most(dbm: u8) -> Applied<&'static str> {
    started_at(
        "adopted",
        StartedLevel::Known(KnownLevel::AtMost(TxLevel::from_dbm(dbm))),
    )
}

#[rstest]
#[case::a_start_carries_the_level_set_before_it(
    Applied::Stopped,
    &[Act::CreateInterface, Act::PowerBeforeStart(15), Act::Start("new")],
    started("new", Some(15))
)]
#[case::a_start_with_no_level_before_it_records_none(
    Applied::Stopped,
    &[Act::CreateInterface, Act::Start("new")],
    started("new", None)
)]
#[case::the_regdomain_between_changes_nothing(
    Applied::Stopped,
    &[Act::Regdomain, Act::CreateInterface, Act::PowerBeforeStart(15), Act::Start("new")],
    started("new", Some(15))
)]
#[case::an_interface_whose_tx_power_failed_is_radiods(
    Applied::Stopped,
    &[Act::CreateInterface],
    interface_created(None)
)]
// ADR-225 item 3: the set reported done, so its level is the interface's, whether the start that
// did not report done came up or not (ADR-192).
#[case::a_level_set_for_a_start_that_did_not_report_done_is_the_interfaces(
    Applied::Stopped,
    &[Act::CreateInterface, Act::PowerBeforeStart(15)],
    interface_created(Some(15))
)]
#[case::a_start_on_the_interface_radiod_created_carries_its_level(
    interface_created(Some(14)),
    &[Act::PowerBeforeStart(15), Act::Start("new")],
    started("new", Some(15))
)]
#[case::a_failed_start_keeps_the_interface_radiod_created_at_its_new_level(
    interface_created(Some(14)),
    &[Act::PowerBeforeStart(15)],
    interface_created(Some(15))
)]
#[case::a_stop_removes_the_interface_radiod_created(
    interface_created(Some(15)),
    &[Act::Stop],
    Applied::Stopped
)]
#[case::a_restart_records_the_new_plan_at_its_new_level(
    started("old", Some(12)),
    &[Act::Stop, Act::CreateInterface, Act::PowerBeforeStart(15), Act::Start("new")],
    started("new", Some(15))
)]
#[case::a_restart_whose_start_failed_keeps_its_new_interface_at_its_level(
    started("old", Some(12)),
    &[Act::Stop, Act::CreateInterface, Act::PowerBeforeStart(15)],
    interface_created(Some(15))
)]
#[case::a_restart_whose_creation_failed_is_stopped(
    started("old", Some(12)),
    &[Act::Stop],
    Applied::Stopped
)]
#[case::a_start_after_the_interface_went_carries_its_new_level(
    started("old", Some(12)),
    &[Act::CreateInterface, Act::PowerBeforeStart(14), Act::Start("old")],
    started("old", Some(14))
)]
#[case::a_failed_start_after_the_interface_went_leaves_the_new_interface_at_its_level(
    started("old", Some(12)),
    &[Act::CreateInterface, Act::PowerBeforeStart(14)],
    interface_created(Some(14))
)]
// A running band whose supplicant ended is started again on its interface (`unit-stopped`): a
// start that did not report done leaves the level just set in force, not the older one.
#[case::a_restart_on_its_interface_that_did_not_report_done_keeps_the_level_set(
    started("old", Some(12)),
    &[Act::PowerBeforeStart(15)],
    started("old", Some(15))
)]
#[case::a_running_bands_level_is_recorded(
    started("old", None),
    &[Act::PowerNotSet(15)],
    started("old", Some(15))
)]
#[case::a_stop_forgets_the_level(started("old", Some(15)), &[Act::Stop], Applied::Stopped)]
fn a_runs_actions_change_the_record_in_their_order(
    #[case] before: Applied<&'static str>,
    #[case] done: &[Act],
    #[case] after: Applied<&'static str>,
) {
    let mut band = ObservedBand {
        readings: Readings::UNKNOWN,
        applied: before,
    };
    band.record(done.iter().copied().map(action), None);
    assert_eq!(band.applied, after);
}

/// A band started with `plan`, at most at `dbm`.
const fn started_at_most(plan: &'static str, dbm: u8) -> Applied<&'static str> {
    started_at(
        plan,
        StartedLevel::Known(KnownLevel::AtMost(TxLevel::from_dbm(dbm))),
    )
}

/// radiod's own interface, at most at `dbm`.
const fn interface_at_most(dbm: u8) -> Applied<&'static str> {
    Applied::InterfaceCreated {
        tx_power: Some(KnownLevel::AtMost(TxLevel::from_dbm(dbm))),
    }
}

/// ADR-227 (owner decision of 2027-01-01): a TX power set that did not report done may have
/// applied, as no failure tells a timeout from a refusal (ADR-192). An exact level or a bound
/// becomes a bound at the highest of it, the level read back before the set and the set's level;
/// an estimate becomes unknown, `set-failed`; an unknown level stays unknown; radiod's own
/// interface with no level yet is bounded at the set's level. Any other failed action leaves the
/// record as the actions before it did.
#[rstest]
#[case::an_exact_level_below_the_sets(
    started("old", Some(13)),
    &[],
    Act::PowerNotSet(15),
    started_at_most("old", 15)
)]
#[case::an_exact_level_above_the_sets(
    started("old", Some(15)),
    &[],
    Act::PowerNotSet(13),
    started_at_most("old", 15)
)]
#[case::a_bound_above_the_sets(adopted_at_most(15), &[], Act::PowerNotSet(13), adopted_at_most(15))]
#[case::a_read_back_above_both(
    started("old", Some(12)),
    &[],
    Act::PowerReadBack { set: 13, read: 15 },
    started_at_most("old", 15)
)]
#[case::an_estimate(
    started("old", None),
    &[],
    Act::PowerNotSet(15),
    started_at("old", StartedLevel::Unknown(LevelUnknown::SetFailed))
)]
#[case::an_estimate_read_back(
    started("old", None),
    &[],
    Act::PowerReadBack { set: 13, read: 15 },
    started_at("old", StartedLevel::Unknown(LevelUnknown::SetFailed))
)]
#[case::an_unknown_level_stays_unknown(
    started_at("old", StartedLevel::Unknown(LevelUnknown::NotKept)),
    &[],
    Act::PowerNotSet(15),
    started_at("old", StartedLevel::Unknown(LevelUnknown::NotKept))
)]
#[case::a_first_set_on_radiods_interface(
    interface_created(None),
    &[],
    Act::PowerBeforeStart(15),
    interface_at_most(15)
)]
#[case::a_set_above_the_level_on_radiods_interface(
    interface_created(Some(13)),
    &[],
    Act::PowerBeforeStart(15),
    interface_at_most(15)
)]
// A running band whose supplicant ended is set its level again before its start.
#[case::a_set_before_a_restart_on_its_interface(
    started("old", Some(15)),
    &[],
    Act::PowerBeforeStart(13),
    started_at_most("old", 15)
)]
#[case::after_the_actions_that_ran(
    Applied::Stopped,
    &[Act::CreateInterface],
    Act::PowerBeforeStart(15),
    interface_at_most(15)
)]
// ADR-225 item 3: the set reported done, so its level is the interface's, exactly.
#[case::a_failed_start_leaves_the_level_set_before_it(
    interface_created(Some(14)),
    &[Act::PowerBeforeStart(15)],
    Act::Start("new"),
    interface_created(Some(15))
)]
#[case::another_failed_action(started("old", Some(15)), &[], Act::Stop, started("old", Some(15)))]
fn a_failed_tx_power_set_leaves_a_bound_or_an_unknown_level(
    #[case] before: Applied<&'static str>,
    #[case] done: &[Act],
    #[case] failed: Act,
    #[case] after: Applied<&'static str>,
) {
    let mut band = ObservedBand {
        readings: Readings::UNKNOWN,
        applied: before,
    };
    band.record(
        done.iter().copied().map(action),
        Some(&action(failed).without_plan()),
    );
    assert_eq!(band.applied, after);
}

/// What the shell reads of a band it adopts: its interface, not joined, and its unit `unit`.
const fn read_with(unit: UnitState) -> Readings {
    Readings {
        link: Reading::Known(MeshLink::NotJoined(testing::INTERFACE)),
        unit: Reading::Known(unit),
        ..Readings::UNKNOWN
    }
}

/// ADR-226 items 3 and 5 to 7: an adoption records the higher of radiod's own level and the bound its
/// shell kept for the band's interface, both at or above the level in force (of two at one level,
/// the exact one), after radiod's restart and within a run alike; with the shell handing no bounds,
/// radiod's own level or the plan's estimate; with the shell keeping bounds and none for that
/// interface, or none readable, an unknown level, radiod's own or not (owner decision of
/// 2027-01-01). A refused adoption and a start radiod recorded take none of it.
#[rstest]
#[case::after_a_restart_the_bound_fills_the_record(
    Applied::Stopped,
    UnitState::Running,
    testing::level_bound(testing::INTERFACE, 15),
    (Adoption::Recorded, adopted_at_most(15))
)]
#[case::with_no_bounds_handed_the_plan_estimates_it(
    Applied::Stopped,
    UnitState::Running,
    LevelBoundReading::Unread,
    (Adoption::Recorded, started("adopted", None))
)]
#[case::a_bound_of_another_interface_leaves_it_unknown(
    Applied::Stopped,
    UnitState::Running,
    testing::level_bound(testing::REPLACED, 15),
    (
        Adoption::Recorded,
        started_at("adopted", StartedLevel::Unknown(LevelUnknown::NotKept))
    )
)]
#[case::no_bound_for_the_band_leaves_it_unknown(
    Applied::Stopped,
    UnitState::Running,
    LevelBoundReading::Read(None),
    (
        Adoption::Recorded,
        started_at("adopted", StartedLevel::Unknown(LevelUnknown::NotKept))
    )
)]
#[case::bounds_not_readable_leave_it_unknown(
    Applied::Stopped,
    UnitState::Running,
    LevelBoundReading::Failed,
    (
        Adoption::Recorded,
        started_at("adopted", StartedLevel::Unknown(LevelUnknown::Unreadable))
    )
)]
// A later set of 15 dBm did not report done: it may have applied.
#[case::a_bound_above_radiods_own_level_wins(
    interface_created(Some(14)),
    UnitState::Running,
    testing::level_bound(testing::INTERFACE, 15),
    (Adoption::Recorded, adopted_at_most(15))
)]
#[case::radiods_own_level_above_the_bound_wins(
    interface_created(Some(16)),
    UnitState::Running,
    testing::level_bound(testing::INTERFACE, 15),
    (Adoption::Recorded, started("adopted", Some(16)))
)]
#[case::at_one_level_the_exact_one(
    interface_created(Some(15)),
    UnitState::Running,
    testing::level_bound(testing::INTERFACE, 15),
    (Adoption::Recorded, started("adopted", Some(15)))
)]
// A higher set that did not report done may have applied.
#[case::radiods_own_level_with_no_bound_for_its_interface(
    interface_created(Some(14)),
    UnitState::Running,
    LevelBoundReading::Read(None),
    (
        Adoption::Recorded,
        started_at("adopted", StartedLevel::Unknown(LevelUnknown::NotKept))
    )
)]
#[case::radiods_own_level_with_no_bound_readable(
    interface_created(Some(14)),
    UnitState::Running,
    LevelBoundReading::Failed,
    (
        Adoption::Recorded,
        started_at("adopted", StartedLevel::Unknown(LevelUnknown::Unreadable))
    )
)]
#[case::radiods_own_level_with_no_bounds_handed(
    interface_created(Some(14)),
    UnitState::Running,
    LevelBoundReading::Unread,
    (Adoption::Recorded, started("adopted", Some(14)))
)]
// Within a run too: the shell wrote its bound before a set that failed.
#[case::radiods_own_record_without_a_level_is_filled(
    interface_created(None),
    UnitState::Running,
    testing::level_bound(testing::INTERFACE, 15),
    (Adoption::Recorded, adopted_at_most(15))
)]
#[case::a_refused_adoption_takes_none(
    Applied::Stopped,
    UnitState::Inactive,
    testing::level_bound(testing::INTERFACE, 15),
    (Adoption::UnitNotRunning, Applied::Stopped)
)]
#[case::a_start_radiod_recorded_stands(
    started("old", Some(12)),
    UnitState::Running,
    testing::level_bound(testing::INTERFACE, 15),
    (Adoption::RecordKept, started("old", Some(12)))
)]
fn an_adoption_records_the_higher_of_radiods_level_and_its_shells_bound(
    #[case] before: Applied<&'static str>,
    #[case] unit: UnitState,
    #[case] kept: LevelBoundReading,
    #[case] expected: (Adoption, Applied<&'static str>),
) {
    let mut band = ObservedBand {
        readings: read_with(unit),
        applied: before,
    };
    let adoption = band.adopt(Adopted::checked("adopted"), kept);
    assert_eq!((adoption, band.applied), expected);
}
