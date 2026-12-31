// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of radiod's record: how a run's actions, in their order, change it (ADR-193: the TX power
//! before the start; ADR-196: the interface before the TX power). The plans are labels, as the
//! record keeps a plan without reading it.

use rstest::rstest;
use skein_common::config::BandVerdict;
use skein_common::tx_power::{TxLevel, TxPower};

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
    /// The start with this plan.
    Start(&'static str),
}

/// The formula's power on the test node's `mesh24` (15 dBm with the default antenna) with a card
/// whose maximum is `dbm`, for a level at most 15 dBm.
#[track_caller]
fn power(dbm: u8) -> TxPower {
    let desired = testing::desired(GROUND);
    let BandVerdict::Run(plan) = desired.mesh24() else {
        panic!("mesh24 runs")
    };
    let power = plan.tx_ceiling().with_card_max(TxLevel::from_dbm(dbm));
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
            reason: TxPowerReason::BeforeStart,
        },
        Act::PowerNotSet(dbm) => BandAction::SetTxPower {
            power: power(dbm),
            reason: TxPowerReason::NotSet,
        },
        Act::Start(plan) => BandAction::Start {
            plan,
            reason: StartReason::NotStarted,
        },
    }
}

/// radiod started the band with `plan`, and set this TX power since.
const fn started(plan: &'static str, dbm: Option<u8>) -> Applied<&'static str> {
    Applied::Started {
        plan,
        tx_power: match dbm {
            Some(dbm) => Some(TxLevel::from_dbm(dbm)),
            None => None,
        },
    }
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
    Applied::InterfaceCreated
)]
#[case::a_level_for_a_start_that_did_not_run_is_not_recorded(
    Applied::Stopped,
    &[Act::CreateInterface, Act::PowerBeforeStart(15)],
    Applied::InterfaceCreated
)]
#[case::a_start_on_the_interface_radiod_created_carries_its_level(
    Applied::InterfaceCreated,
    &[Act::PowerBeforeStart(15), Act::Start("new")],
    started("new", Some(15))
)]
#[case::a_failed_start_keeps_the_interface_radiod_created(
    Applied::InterfaceCreated,
    &[Act::PowerBeforeStart(15)],
    Applied::InterfaceCreated
)]
#[case::a_stop_removes_the_interface_radiod_created(
    Applied::InterfaceCreated,
    &[Act::Stop],
    Applied::Stopped
)]
#[case::a_restart_records_the_new_plan_at_its_new_level(
    started("old", Some(12)),
    &[Act::Stop, Act::CreateInterface, Act::PowerBeforeStart(15), Act::Start("new")],
    started("new", Some(15))
)]
#[case::a_restart_whose_start_failed_keeps_its_new_interface(
    started("old", Some(12)),
    &[Act::Stop, Act::CreateInterface, Act::PowerBeforeStart(15)],
    Applied::InterfaceCreated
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
#[case::a_failed_start_after_the_interface_went_leaves_the_new_interface(
    started("old", Some(12)),
    &[Act::CreateInterface, Act::PowerBeforeStart(14)],
    Applied::InterfaceCreated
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
    band.record(done.iter().copied().map(action));
    assert_eq!(band.applied, after);
}
