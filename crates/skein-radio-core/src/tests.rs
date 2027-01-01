// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the desired state and of every label's text form.

use skein_common::testing::assert_text_forms;
use skein_config::{BandVerdict, DownReason};

use super::*;
use crate::testing::{self, GROUND, PASSPHRASE};

/// The verdicts of `desired` without their plans.
fn verdicts(desired: &Desired) -> (Result<(), DownReason>, Result<(), DownReason>) {
    fn outcome<P>(verdict: &BandVerdict<P>) -> Result<(), DownReason> {
        match verdict {
            BandVerdict::Run(_) => Ok(()),
            BandVerdict::Down(reason) => Err(reason.clone()),
        }
    }
    (outcome(desired.mesh24()), outcome(desired.mesh5()))
}

#[test]
fn a_configuration_that_cannot_be_read_keeps_both_bands_down() {
    let desired = testing::desired("[node\n");
    assert_eq!(
        verdicts(&desired),
        (Err(DownReason::Unreadable), Err(DownReason::Unreadable))
    );
}

#[test]
fn the_desired_state_keeps_the_validators_plans_and_shares_their_passphrase() {
    let assessment = testing::assessment(GROUND, PASSPHRASE);
    let desired = Desired::from(&assessment);
    let (BandVerdict::Run(mesh24), BandVerdict::Run(mesh5)) = (desired.mesh24(), desired.mesh5())
    else {
        panic!("both bands run: {desired:?}")
    };
    let BandVerdict::Run(validated) = assessment.mesh5() else {
        panic!("mesh5 runs")
    };
    for held in [mesh24.mesh().passphrase(), mesh5.mesh().passphrase()] {
        assert!(std::ptr::eq(held, validated.mesh().passphrase()));
    }
    // The desired state outlives the assessment it came from.
    drop(assessment);
    assert_eq!(verdicts(&desired), (Ok(()), Ok(())));
}

#[test]
fn no_debug_output_of_the_state_holds_the_passphrase() {
    let desired = testing::desired(GROUND);
    let observed = testing::applied(&desired);
    let shown = format!("{desired:?}{desired:#?}{observed:?}{observed:#?}");
    let secret = std::str::from_utf8(PASSPHRASE).expect("ASCII").trim_end();
    assert!(!shown.contains(secret), "{shown}");
}

#[test]
fn plan_changes_have_a_text_form() {
    assert_text_forms::<PlanChange>(&["node-id", "mesh-id", "passphrase", "link", "band-rules"]);
}

#[test]
fn every_actions_kind_has_a_text_form() {
    assert_text_forms::<BandActionKind>(&[
        "stop",
        "set-regdomain",
        "set-coverage-class",
        "create-interface",
        "ipv6-off",
        "set-tx-power",
        "start",
        "set-mesh-nolearn",
    ]);
}

#[test]
fn every_reasons_kind_has_a_text_form() {
    assert_text_forms::<StopReasonKind>(&[
        "verdict-down",
        "plan-changed",
        "unrecorded",
        "unit-may-run",
        "tx-power-lowered",
        "tx-power-unknown",
    ]);
    assert_text_forms::<CreateInterfaceReasonKind>(&["not-present", "gone", "after-stop"]);
    assert_text_forms::<Ipv6OffReasonKind>(&["new-interface", "read-on", "unread"]);
    assert_text_forms::<CoverageClassReasonKind>(&["read-back-differs"]);
    assert_text_forms::<MeshNolearnReasonKind>(&["read-off"]);
    assert_text_forms::<StartReasonKind>(&["not-started", "unit-stopped"]);
    assert_text_forms::<TxPowerReasonKind>(&[
        "before-start",
        "not-set",
        "read-back-differs",
        "recorded-differs",
    ]);
    assert_text_forms::<RegdomainReasonKind>(&["read-back-differs"]);
    assert_text_forms::<SettledKind>(&["runs", "down", "link-unread"]);
}

#[test]
fn every_unit_reading_has_a_text_form() {
    assert_text_forms::<UnitState>(&["inactive", "failed", "running"]);
    assert_text_forms::<MayRun>(&["running", "unread"]);
    assert_text_forms::<LevelUnknown>(&["not-kept", "unreadable", "set-failed"]);
    assert_text_forms::<Adoption>(&[
        "recorded",
        "record-kept",
        "no-interface",
        "interface-unread",
        "unit-not-running",
        "unit-unread",
    ]);
}

#[test]
fn every_wake_up_and_outcome_has_a_text_form() {
    assert_text_forms::<EventSource>(&["rtnetlink", "nl80211", "batman-adv", "wpa-supplicant"]);
    assert_text_forms::<Loss>(&[
        "netlink-overrun",
        "netlink-closed",
        "wpa-supplicant-lost",
        "driver-reload",
    ]);
    assert_text_forms::<WakeKind>(&["start", "desired-changed", "event", "lost", "periodic"]);
    assert_text_forms::<OutcomeKind>(&[
        "observe",
        "not-due",
        "planned",
        "nothing-to-do",
        "converged",
        "unconverged",
    ]);
}
