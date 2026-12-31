// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use rstest::rstest;
use serde_json::json;
use skein_common::name::assert_text_forms;
use skein_common::non_empty::NonEmpty;
use strum::VariantArray;

use super::*;

#[test]
fn down_kinds_print_as_their_reasons_labels_and_parse_back() {
    assert_text_forms::<DownKind>(&[
        "config-unreadable",
        "disabled-in-image",
        "not-provisioned",
        "callsign-required",
        "mounting-unset",
        "mounting-forbids-band",
        "antenna-data-invalid",
        "tx-power-below-minimum",
    ]);
}

#[test]
fn checks_print_as_their_names_in_05_4_and_parse_back() {
    assert_text_forms::<CheckId>(&["A1", "A4", "A6", "A14", "A16"]);
}

#[test]
fn config_error_kinds_print_as_their_errors_labels_and_parse_back() {
    assert_text_forms::<ConfigErrorKind>(&[
        "defaults-toml-invalid",
        "node-toml-invalid",
        "profiles-json-invalid",
        "config-value-missing",
        "profile-not-shipped",
        "config-io",
    ]);
}

#[rstest]
#[case::run(BandState::Run, json!({"state": "run"}))]
#[case::down_for_a_check(
    BandState::Down(DownReason::MountingUnset),
    json!({"state": "down", "reason": "mounting-unset", "check": "A1"})
)]
#[case::down_for_no_check(
    BandState::Down(DownReason::DisabledInImage),
    json!({"state": "down", "reason": "disabled-in-image", "check": null})
)]
#[case::down_for_missing_items(
    BandState::Down(DownReason::NotProvisioned(missing(&[MissingItem::MeshName, MissingItem::Passphrase]))),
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
            kind: ConfigErrorKind::Io,
            message: "cannot read /persist/skein/node.toml: permission denied".to_owned(),
        },
    };
    for &band in Band::VARIANTS {
        assert_eq!(
            assessment.band(band),
            &BandState::Down(DownReason::Unreadable),
            "{band}"
        );
    }
}

/// The missing items `items`, which the test lists in order.
fn missing(items: &[MissingItem]) -> MissingItems {
    MissingItems::try_from(items.to_vec()).expect("missing items")
}

#[test]
fn missing_items_print_as_their_names_and_parse_back() {
    assert_text_forms::<MissingItem>(&["node-id", "mesh-name", "passphrase"]);
}

#[rstest]
#[case::in_order_once(
    &[MissingItem::NodeId, MissingItem::MeshName],
    &[MissingItem::NodeId, MissingItem::MeshName]
)]
#[case::out_of_order(
    &[MissingItem::Passphrase, MissingItem::NodeId],
    &[MissingItem::NodeId, MissingItem::Passphrase]
)]
#[case::an_item_twice(
    &[MissingItem::Passphrase, MissingItem::NodeId, MissingItem::Passphrase],
    &[MissingItem::NodeId, MissingItem::Passphrase]
)]
fn missing_items_a_server_lists_are_each_once_in_their_order(
    #[case] items: &[MissingItem],
    #[case] expected: &[MissingItem],
) {
    let items = NonEmpty::try_from_vec(items.to_vec()).expect("non-empty");
    assert_eq!(MissingItems::from(items).as_slice(), expected);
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

#[test]
fn a_plan_action_on_the_node_has_no_band() {
    let action = Action {
        band: None,
        action: crate::testing::label("set-regdomain"),
        reason: crate::testing::label("regdomain-differs"),
    };
    let json = json!({"band": null, "action": "set-regdomain", "reason": "regdomain-differs"});
    assert_eq!(serde_json::to_value(&action).ok(), Some(json.clone()));
    assert_eq!(serde_json::from_value::<Action>(json).ok(), Some(action));
}
