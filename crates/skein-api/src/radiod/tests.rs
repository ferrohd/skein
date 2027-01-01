// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::io;
use std::path::PathBuf;

use proptest::prelude::*;
use rstest::rstest;
use serde_json::json;
use skein_common::non_empty::NonEmpty;
use skein_config::testing::below_minimum;
use skein_config::tx_power::AntennaFault;
use skein_passphrase::{PassphraseError, PassphraseProblem};
use skein_radio_core::testing as core_testing;
use skein_radio_core::{Input, RadioCore, Settled, Step};
use skein_settings::{NODE_PATH, SettingsError, SettingsErrorKind};
use strum::VariantArray;

use super::*;
use crate::testing::{down, missing_items, not_provisioned};

/// A reason of the validator's of kind `kind`.
fn reason_of(kind: DownReasonKind) -> config::DownReason {
    match kind {
        DownReasonKind::Unreadable => config::DownReason::Unreadable,
        DownReasonKind::DisabledInImage => config::DownReason::DisabledInImage,
        DownReasonKind::NotProvisioned => config::DownReason::NotProvisioned(
            NonEmpty::try_from_vec(vec![
                config::MissingItem::MeshName,
                config::MissingItem::NodeId,
            ])
            .expect("two items"),
        ),
        DownReasonKind::CallsignRequired => config::DownReason::CallsignRequired,
        DownReasonKind::MountingUnset => config::DownReason::MountingUnset,
        DownReasonKind::MountingForbids => config::DownReason::MountingForbids(Mounting::Uas),
        DownReasonKind::Antenna => config::DownReason::Antenna(AntennaFault::NegativeFeedLoss),
        DownReasonKind::TxPowerBelowMinimum => {
            config::DownReason::TxPowerBelowMinimum(below_minimum())
        }
    }
}

#[test]
fn a_validator_reason_becomes_its_kind_with_its_items_only_when_not_provisioned() {
    for &kind in DownReasonKind::VARIANTS {
        let down = Down::from(&reason_of(kind));
        let items = match kind {
            DownReasonKind::NotProvisioned => Some(missing_items(&[
                MissingItemKind::NodeId,
                MissingItemKind::MeshName,
            ])),
            DownReasonKind::Unreadable
            | DownReasonKind::DisabledInImage
            | DownReasonKind::CallsignRequired
            | DownReasonKind::MountingUnset
            | DownReasonKind::MountingForbids
            | DownReasonKind::Antenna
            | DownReasonKind::TxPowerBelowMinimum => None,
        };
        assert_eq!(
            (down.reason(), down.check(), down.missing()),
            (kind, kind.check(), items.as_ref()),
            "{kind}"
        );
    }
}

#[test]
fn a_band_is_not_down_for_not_provisioned_without_its_items() {
    assert_eq!(
        Down::new(DownReasonKind::NotProvisioned),
        Err(BodyError::NotProvisionedWithoutItems)
    );
}

#[test]
fn a_band_down_for_any_other_reason_lists_no_items() {
    for &kind in DownReasonKind::VARIANTS {
        if kind == DownReasonKind::NotProvisioned {
            continue;
        }
        let down = Down::new(kind).expect("not not-provisioned");
        assert_eq!(
            (down.reason(), down.check(), down.missing()),
            (kind, kind.check(), None),
            "{kind}"
        );
    }
}

#[test]
fn a_band_not_provisioned_lists_its_items() {
    let items = missing_items(&[MissingItemKind::Passphrase]);
    let down = Down::not_provisioned(items.clone());
    assert_eq!(
        (down.reason(), down.check(), down.missing()),
        (DownReasonKind::NotProvisioned, None, Some(&items))
    );
}

#[test]
fn a_config_problem_says_the_error_with_its_sources() {
    let problem = ConfigProblem::from(&ConfigError::Settings(SettingsError::Io {
        path: PathBuf::from(NODE_PATH),
        source: io::Error::from(io::ErrorKind::PermissionDenied),
    }));
    assert_eq!(
        problem.kind,
        ConfigErrorKind::Settings(SettingsErrorKind::Io)
    );
    assert_eq!(
        problem.message,
        "cannot read /persist/skein/node.toml: permission denied"
    );
}

#[rstest]
#[case::run(BandState::Run, json!({"state": "run"}))]
#[case::down_for_a_check(
    down(DownReasonKind::MountingUnset),
    json!({"state": "down", "reason": "mounting-unset", "check": "A1"})
)]
#[case::down_for_no_check(
    down(DownReasonKind::DisabledInImage),
    json!({"state": "down", "reason": "disabled-in-image", "check": null})
)]
#[case::down_for_missing_items(
    not_provisioned(&[MissingItemKind::MeshName, MissingItemKind::Passphrase]),
    json!({
        "state": "down", "reason": "not-provisioned", "check": null,
        "missing": ["mesh-name", "passphrase"],
    })
)]
fn a_band_state_is_written_with_its_reason_and_check_and_parses_back(
    #[case] state: BandState,
    #[case] expected: serde_json::Value,
) {
    assert_eq!(serde_json::to_value(&state).ok(), Some(expected.clone()));
    assert_eq!(
        serde_json::from_value::<BandState>(expected).ok(),
        Some(state)
    );
}

#[rstest]
#[case::a_check_that_is_not_the_reasons(
    json!({"state": "down", "reason": "mounting-unset", "check": "A4"}),
    "a band down for mounting-unset has check A4, not A1"
)]
#[case::a_check_for_a_reason_without_one(
    json!({"state": "down", "reason": "not-provisioned", "check": "A1", "missing": ["node-id"]}),
    "a band down for not-provisioned has check A1, not null"
)]
#[case::no_check_for_a_reason_with_one(
    json!({"state": "down", "reason": "antenna-data-invalid", "check": null}),
    "a band down for antenna-data-invalid has check null, not A6"
)]
#[case::a_check_that_does_not_exist(
    json!({"state": "down", "reason": "mounting-unset", "check": "A99"}),
    "unknown check \"A99\""
)]
#[case::a_reason_that_does_not_exist(
    json!({"state": "down", "reason": "tired", "check": null}),
    "unknown down reason \"tired\""
)]
#[case::a_reason_on_a_band_that_runs(
    json!({"state": "run", "reason": "mounting-unset"}),
    "unknown field `reason`"
)]
#[case::a_band_down_without_its_check(
    json!({"state": "down", "reason": "not-provisioned", "missing": ["node-id"]}),
    "missing field `check`"
)]
#[case::not_provisioned_without_its_items(
    json!({"state": "down", "reason": "not-provisioned", "check": null}),
    "a band down for not-provisioned lists no missing items"
)]
#[case::not_provisioned_with_null_items(
    json!({"state": "down", "reason": "not-provisioned", "check": null, "missing": null}),
    "invalid type: null"
)]
#[case::missing_items_on_another_reason(
    json!({"state": "down", "reason": "disabled-in-image", "check": null, "missing": ["node-id"]}),
    "a band down for disabled-in-image lists missing items, which only not-provisioned has"
)]
#[case::missing_items_on_a_band_that_runs(
    json!({"state": "run", "missing": ["node-id"]}),
    "unknown field `missing`"
)]
#[case::an_unknown_missing_item(
    json!({"state": "down", "reason": "not-provisioned", "check": null, "missing": ["callsign"]}),
    "unknown missing item \"callsign\""
)]
#[case::an_empty_list_of_missing_items(
    json!({"state": "down", "reason": "not-provisioned", "check": null, "missing": []}),
    "the missing items are an empty list"
)]
#[case::a_missing_item_twice(
    json!({"state": "down", "reason": "not-provisioned", "check": null, "missing": ["passphrase", "passphrase"]}),
    "are not each once, in the order node-id, mesh-name, passphrase"
)]
#[case::missing_items_out_of_order(
    json!({"state": "down", "reason": "not-provisioned", "check": null, "missing": ["passphrase", "node-id"]}),
    "are not each once, in the order node-id, mesh-name, passphrase"
)]
#[case::a_state_that_does_not_exist(json!({"state": "idle"}), "unknown variant `idle`")]
fn a_band_state_radiod_never_sends_is_refused(
    #[case] body: serde_json::Value,
    #[case] expected: &str,
) {
    let error = serde_json::from_value::<BandState>(body).expect_err("refused");
    assert!(error.to_string().contains(expected), "{error}");
}

#[test]
fn an_unreadable_configuration_keeps_both_bands_down() {
    let assessment = Assessment::Unreadable {
        error: ConfigProblem {
            kind: ConfigErrorKind::Settings(SettingsErrorKind::Node),
            message: "node.toml is not valid".to_owned(),
        },
    };
    for &band in Band::VARIANTS {
        assert_eq!(
            assessment.band(band),
            &down(DownReasonKind::Unreadable),
            "{band}"
        );
    }
}

#[test]
fn missing_items_are_each_once_in_their_order_whatever_the_list() {
    let items = NonEmpty::try_from_vec(vec![
        config::MissingItem::Passphrase(PassphraseProblem::NoFile),
        config::MissingItem::NodeId,
        config::MissingItem::Passphrase(PassphraseProblem::Invalid(
            PassphraseError::NotPrintableAscii,
        )),
    ])
    .expect("non-empty");
    assert_eq!(
        MissingItems::from(&items).as_slice(),
        [MissingItemKind::NodeId, MissingItemKind::Passphrase]
    );
}

#[test]
fn a_fresh_node_lacks_every_item_in_order() {
    let assessment = crate::testing::reference_node(None, None);
    let expected = not_provisioned(MissingItemKind::VARIANTS);
    for &band in Band::VARIANTS {
        assert_eq!(assessment.band(band), &expected, "{band}");
    }
}

#[rstest]
#[case::hex_digits("9f86d081884c7d65")]
#[case::empty("")]
#[case::every_character_allowed("!#$%&'()*+,-./09:;<=>?@AZ[\\]^_`az{|}~")]
fn an_opaque_tag_is_a_revision(#[case] text: &str) {
    let revision = Revision::try_from(text.to_owned()).expect("a revision");
    assert_eq!(revision.as_str(), text);
    assert_eq!(revision.entity_tag().to_string(), format!("\"{text}\""));
}

#[rstest]
#[case::a_double_quote("ab\"c")]
#[case::a_space("ab c")]
#[case::a_control_character("ab\tc")]
#[case::delete("ab\u{7f}")]
#[case::non_ascii("abé")]
fn a_text_outside_an_opaque_tag_is_not_a_revision(#[case] text: &str) {
    assert_eq!(
        Revision::try_from(text.to_owned()),
        Err(RevisionError(text.to_owned()))
    );
}

/// Every action of kind `kind` a body can carry: one for each kind of its reasons.
fn actions_of(kind: BandActionKind) -> Vec<Action> {
    fn each<R: Copy + VariantArray>(action: fn(R) -> Action) -> Vec<Action> {
        R::VARIANTS.iter().copied().map(action).collect()
    }
    match kind {
        BandActionKind::Stop => each(Action::Stop),
        BandActionKind::SetRegdomain => each(Action::SetRegdomain),
        BandActionKind::SetCoverageClass => each(Action::SetCoverageClass),
        BandActionKind::CreateInterface => each(Action::CreateInterface),
        BandActionKind::Ipv6Off => each(Action::Ipv6Off),
        BandActionKind::SetTxPower => each(Action::SetTxPower),
        BandActionKind::Start => each(Action::Start),
        BandActionKind::SetMeshNolearn => each(Action::SetMeshNolearn),
    }
}

#[rstest]
#[case::set_regdomain(
    Action::SetRegdomain(RegdomainReasonKind::ReadBack),
    json!({"action": "set-regdomain", "reason": "read-back-differs"})
)]
#[case::stop_for_a_unit_that_may_run(
    Action::Stop(StopReasonKind::UnitMayRun),
    json!({"action": "stop", "reason": "unit-may-run"})
)]
#[case::stop_for_a_band_down(
    Action::Stop(StopReasonKind::Down),
    json!({"action": "stop", "reason": "verdict-down"})
)]
#[case::create_interface(
    Action::CreateInterface(CreateInterfaceReasonKind::NotPresent),
    json!({"action": "create-interface", "reason": "not-present"})
)]
#[case::start_for_a_unit_stopped(
    Action::Start(StartReasonKind::UnitStopped),
    json!({"action": "start", "reason": "unit-stopped"})
)]
#[case::set_tx_power(
    Action::SetTxPower(TxPowerReasonKind::BeforeStart),
    json!({"action": "set-tx-power", "reason": "before-start"})
)]
#[case::set_coverage_class(
    Action::SetCoverageClass(CoverageClassReasonKind::ReadBack),
    json!({"action": "set-coverage-class", "reason": "read-back-differs"})
)]
#[case::ipv6_off_on_a_new_interface(
    Action::Ipv6Off(Ipv6OffReasonKind::NewInterface),
    json!({"action": "ipv6-off", "reason": "new-interface"})
)]
#[case::set_mesh_nolearn(
    Action::SetMeshNolearn(MeshNolearnReasonKind::ReadOff),
    json!({"action": "set-mesh-nolearn", "reason": "read-off"})
)]
fn an_action_is_written_with_its_reason_and_parses_back(
    #[case] action: Action,
    #[case] expected: serde_json::Value,
) {
    assert_eq!(serde_json::to_value(action).ok(), Some(expected.clone()));
    assert_eq!(
        serde_json::from_value::<Action>(expected).ok(),
        Some(action)
    );
}

#[test]
fn every_action_with_each_of_its_reasons_is_its_kinds_and_parses_back() {
    let mut count = 0_usize;
    for &kind in BandActionKind::VARIANTS {
        for action in actions_of(kind) {
            assert_eq!(action.kind(), kind);
            let json = serde_json::to_value(action).expect("serializes");
            assert_eq!(json["action"], kind.to_string(), "{json}");
            assert_eq!(serde_json::from_value::<Action>(json).ok(), Some(action));
            count = count.saturating_add(1);
        }
    }
    // Each action's reasons: 5 stop, 1 regdomain, 1 coverage class, 3 create-interface, 3 IPv6
    // off, 4 TX power, 2 start, 1 `mesh_nolearn`.
    assert_eq!(count, 20);
}

#[rstest]
#[case::a_reason_of_another_action(
    json!({"action": "start", "reason": "before-start"}),
    "unknown start reason \"before-start\""
)]
#[case::an_action_the_core_has_not(
    json!({"action": "join-mesh", "reason": "not-started"}),
    "unknown band action \"join-mesh\""
)]
#[case::a_reason_the_core_has_not(
    json!({"action": "create-interface", "reason": "interface-missing"}),
    "unknown create-interface reason \"interface-missing\""
)]
#[case::an_action_without_its_reason(json!({"action": "stop"}), "missing field `reason`")]
#[case::an_action_with_a_band(
    json!({"band": "mesh24", "action": "stop", "reason": "unrecorded"}),
    "unknown field `band`"
)]
fn an_action_radiod_never_sends_is_refused(
    #[case] body: serde_json::Value,
    #[case] expected: &str,
) {
    let error = serde_json::from_value::<Action>(body).expect_err("refused");
    assert!(error.to_string().contains(expected), "{error}");
}

/// The actions `actions`.
///
/// # Panics
/// If they are not a band's actions, at the caller's line.
#[track_caller]
fn actions(actions: &[Action]) -> Actions {
    Actions::try_from(actions.to_vec()).expect("a band's actions")
}

#[rstest]
#[case::settled(BandSteps::Settled(SettledKind::Down), json!({"settled": "down"}))]
// ADR-217: a band that waits for its link's reading.
#[case::link_unread(
    BandSteps::Settled(SettledKind::LinkUnread),
    json!({"settled": "link-unread"})
)]
#[case::actions(
    BandSteps::Act(actions(&[
        Action::SetTxPower(TxPowerReasonKind::BeforeStart),
        Action::Start(StartReasonKind::NotStarted),
    ])),
    json!({"actions": [
        {"action": "set-tx-power", "reason": "before-start"},
        {"action": "start", "reason": "not-started"},
    ]})
)]
fn a_bands_steps_are_written_as_one_key_and_parse_back(
    #[case] steps: BandSteps,
    #[case] expected: serde_json::Value,
) {
    assert_eq!(serde_json::to_value(&steps).ok(), Some(expected.clone()));
    assert_eq!(
        serde_json::from_value::<BandSteps>(expected).ok(),
        Some(steps)
    );
}

#[rstest]
#[case::no_action(json!({"actions": []}), "a band's actions are an empty list")]
#[case::a_kind_twice(
    json!({"actions": [
        {"action": "stop", "reason": "unrecorded"},
        {"action": "stop", "reason": "unit-may-run"},
    ]}),
    "a band's actions list stop twice"
)]
#[case::a_kind_before_one_that_runs_earlier(
    json!({"actions": [
        {"action": "start", "reason": "not-started"},
        {"action": "set-tx-power", "reason": "before-start"},
    ]}),
    "a band's actions list set-tx-power after start, not in the order the shell runs them"
)]
#[case::a_kind_twice_apart(
    json!({"actions": [
        {"action": "stop", "reason": "unrecorded"},
        {"action": "start", "reason": "not-started"},
        {"action": "stop", "reason": "verdict-down"},
    ]}),
    "a band's actions list stop after start"
)]
#[case::a_reason_the_core_has_not(json!({"settled": "idle"}), "unknown settled reason \"idle\"")]
#[case::settled_with_actions(
    json!({"settled": "runs", "actions": [{"action": "stop", "reason": "unrecorded"}]}),
    "map with a single key"
)]
#[case::neither(json!({}), "map with a single key")]
fn band_steps_radiod_never_sends_are_refused(
    #[case] body: serde_json::Value,
    #[case] expected: &str,
) {
    let error = serde_json::from_value::<BandSteps>(body).expect_err("refused");
    assert!(error.to_string().contains(expected), "{error}");
}

/// A band settled: it runs.
const fn settled() -> BandSteps {
    BandSteps::Settled(SettledKind::Runs)
}

/// A band with an action.
fn acting() -> BandSteps {
    BandSteps::Act(actions(&[Action::Stop(StopReasonKind::Unrecorded)]))
}

#[rstest]
#[case::observe(
    OutcomeKind::Observe,
    Err(BodyError::NotAPlan(OutcomeKind::Observe)),
    Err(BodyError::NotAPlan(OutcomeKind::Observe))
)]
#[case::not_due(
    OutcomeKind::NotDue,
    Err(BodyError::NotAPlan(OutcomeKind::NotDue)),
    Err(BodyError::NotAPlan(OutcomeKind::NotDue))
)]
#[case::planned(
    OutcomeKind::Planned,
    Err(BodyError::NoBandActs(OutcomeKind::Planned)),
    Ok(())
)]
#[case::nothing_to_do(
    OutcomeKind::NothingToDo,
    Ok(()),
    Err(BodyError::BandActs(OutcomeKind::NothingToDo))
)]
#[case::converged(
    OutcomeKind::Converged,
    Ok(()),
    Err(BodyError::BandActs(OutcomeKind::Converged))
)]
#[case::unconverged(
    OutcomeKind::Unconverged,
    Err(BodyError::NoBandActs(OutcomeKind::Unconverged)),
    Ok(())
)]
fn a_plans_outcome_is_a_plans_and_says_whether_a_band_acts(
    #[case] outcome: OutcomeKind,
    #[case] every_band_settled: Result<(), BodyError>,
    #[case] mesh5_acting: Result<(), BodyError>,
) {
    let made =
        |bands| LastPlan::new(outcome, bands).map(|plan| assert_eq!(plan.outcome(), outcome));
    assert_eq!(made(PerBand::new(settled(), settled())), every_band_settled);
    assert_eq!(made(PerBand::new(settled(), acting())), mesh5_acting);
}

#[rstest]
#[case::an_outcome_that_is_no_plans(
    json!({"outcome": "observe", "bands": {"mesh24": {"settled": "runs"}, "mesh5": {"settled": "runs"}}}),
    "outcome observe is not a plan's"
)]
#[case::planned_with_nothing_to_do(
    json!({"outcome": "planned", "bands": {"mesh24": {"settled": "runs"}, "mesh5": {"settled": "runs"}}}),
    "a plan with outcome planned has no band with actions"
)]
#[case::converged_with_an_action(
    json!({"outcome": "converged", "bands": {
        "mesh24": {"settled": "runs"},
        "mesh5": {"actions": [{"action": "start", "reason": "unit-stopped"}]},
    }}),
    "a plan with outcome converged has a band with actions"
)]
#[case::an_outcome_the_core_has_not(
    json!({"outcome": "out-of-sync", "bands": {"mesh24": {"settled": "runs"}, "mesh5": {"settled": "runs"}}}),
    "unknown outcome \"out-of-sync\""
)]
#[case::the_old_list_of_actions(
    json!({"outcome": "nothing-to-do", "actions": []}),
    "unknown field `actions`"
)]
fn a_plan_radiod_never_sends_is_refused(#[case] body: serde_json::Value, #[case] expected: &str) {
    let error = serde_json::from_value::<LastPlan>(body).expect_err("refused");
    assert!(error.to_string().contains(expected), "{error}");
}

#[test]
fn every_kind_of_action_runs_after_those_before_it_alone() {
    for (i, &first) in BandActionKind::VARIANTS.iter().enumerate() {
        for (j, &then) in BandActionKind::VARIANTS.iter().enumerate() {
            assert_eq!(runs_after(first, then), i < j, "{first}, {then}");
        }
    }
}

/// What radiod's core plans first for a `ground` node of which the shell read each band's link,
/// with no interface, and nothing else: every band acts. Its status, after that step.
fn a_ground_nodes_first_plan() -> (Step, skein_radio_core::Status) {
    let t0 = core_testing::start();
    let (mut core, _observe) = RadioCore::start(core_testing::desired(core_testing::GROUND), t0);
    let step = core.handle(Input::Observed(core_testing::fresh().into()), t0);
    (step, core.status())
}

#[test]
fn a_core_that_has_not_planned_has_no_last_plan() {
    let (core, step) = RadioCore::start(
        core_testing::desired(core_testing::GROUND),
        core_testing::start(),
    );
    assert_eq!(
        LastPlan::try_from((step.outcome(), &core.status())),
        Err(BodyError::NoPlan)
    );
}

#[test]
fn a_core_plan_is_its_steps_outcome_with_each_bands_steps() {
    let (step, status) = a_ground_nodes_first_plan();
    assert_eq!(step.outcome(), &Outcome::Planned(Bands::Both));
    let plan = LastPlan::try_from((step.outcome(), &status)).expect("a plan");
    assert_eq!(plan.outcome(), OutcomeKind::Planned);
    // Each band's unit unread: it may run, so it is stopped before its interface (ADR-196 item 4);
    // the start waits for IPv6 read off on the new one (ADR-180 item 9).
    let expected = BandSteps::Act(actions(&[
        Action::Stop(StopReasonKind::UnitMayRun),
        Action::CreateInterface(CreateInterfaceReasonKind::NotPresent),
        Action::Ipv6Off(Ipv6OffReasonKind::NewInterface),
    ]));
    assert_eq!(plan.bands(), &PerBand::new(expected.clone(), expected));
}

/// ADR-225 item 1: a run after which each band's link is unread, and nothing else is left for it,
/// converges, each band with its reason `link-unread`, and `/state` carries the pair.
#[test]
fn a_run_that_leaves_each_link_unread_is_a_converged_plan_of_link_unread_bands() {
    use skein_radio_core::{BandResult, Command};

    let t0 = core_testing::start();
    let (mut core, _observe) = RadioCore::start(core_testing::desired(core_testing::GROUND), t0);
    let step = core.handle(Input::Observed(core_testing::fresh().into()), t0);
    let Some(Command::Run(plan)) = step.into_command() else {
        panic!("the first plan runs")
    };
    let ran = plan
        .ran(BandResult::Done, BandResult::Done, core_testing::unread())
        .expect("each band's own actions");
    let step = core.handle(Input::Ran(ran), t0);
    let plan = LastPlan::try_from((step.outcome(), &core.status())).expect("a plan");
    assert_eq!(plan.outcome(), OutcomeKind::Converged);
    let waits = BandSteps::Settled(SettledKind::LinkUnread);
    assert_eq!(plan.bands(), &PerBand::new(waits.clone(), waits));
}

/// Every band settled, each running.
const RUNS: PerBand<Settled> = PerBand::new(Settled::Runs, Settled::Runs);

#[rstest]
#[case::not_due(Outcome::NotDue, BodyError::NotAPlan(OutcomeKind::NotDue))]
#[case::nothing_to_do(
    Outcome::NothingToDo(RUNS),
    BodyError::BandActs(OutcomeKind::NothingToDo)
)]
#[case::converged(Outcome::Converged(RUNS), BodyError::BandActs(OutcomeKind::Converged))]
#[case::planned_on_one_band(
    Outcome::Planned(Bands::Mesh24),
    BodyError::ActingBandsDiffer(OutcomeKind::Planned)
)]
#[case::unconverged_on_the_other(
    Outcome::Unconverged(Bands::Mesh5),
    BodyError::ActingBandsDiffer(OutcomeKind::Unconverged)
)]
fn an_outcome_its_cores_steps_contradict_is_no_last_plan(
    #[case] outcome: Outcome,
    #[case] expected: BodyError,
) {
    let (_, status) = a_ground_nodes_first_plan();
    assert_eq!(LastPlan::try_from((&outcome, &status)), Err(expected));
}

proptest! {
    /// The validator's revision of any `node.toml` is a revision the checked constructor takes too:
    /// the conversion never makes one a client would refuse.
    #[test]
    fn the_validators_revision_of_any_file_is_an_opaque_tag(bytes: Vec<u8>) {
        let revision = Revision::from(skein_config::Revision::of(&bytes));
        prop_assert_eq!(Revision::try_from(revision.as_str().to_owned()), Ok(revision));
    }
}
