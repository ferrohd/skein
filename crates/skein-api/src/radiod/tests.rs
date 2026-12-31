// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::io;
use std::path::PathBuf;

use rstest::rstest;
use serde_json::json;
use skein_common::config::{NODE_PATH, PassphraseError, PassphraseProblem};
use skein_common::non_empty::NonEmpty;
use skein_common::testing::below_minimum;
use skein_common::tx_power::AntennaFault;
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
    let problem = ConfigProblem::from(&ConfigError::Io {
        path: PathBuf::from(NODE_PATH),
        source: io::Error::from(io::ErrorKind::PermissionDenied),
    });
    assert_eq!(problem.kind, ConfigErrorKind::Io);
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
            kind: ConfigErrorKind::Node,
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
