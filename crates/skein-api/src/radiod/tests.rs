// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::io;
use std::path::PathBuf;

use rstest::rstest;
use serde_json::json;
use skein_common::config::{Inputs, NODE_PATH, PassphraseError, PassphraseProblem, Setting};
use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
use skein_common::name::assert_text_forms;
use skein_common::non_empty::NonEmpty;
use skein_common::tx_power::{self, Antenna, AntennaFault, PowerLimits};
use skein_common::units::{Db, Dbi, Dbm};
use strum::VariantArray;

use super::*;

/// A reason of skein-common's that `kind` labels, for the tests that compare the two.
fn reason_of(kind: DownKind) -> config::DownReason {
    match kind {
        DownKind::Unreadable => config::DownReason::Unreadable,
        DownKind::DisabledInImage => config::DownReason::DisabledInImage,
        DownKind::NotProvisioned => {
            config::DownReason::NotProvisioned(NonEmpty::new(config::MissingItem::MeshName))
        }
        DownKind::CallsignRequired => config::DownReason::CallsignRequired,
        DownKind::MountingUnset => config::DownReason::MountingUnset,
        DownKind::MountingForbids => config::DownReason::MountingForbids(Mounting::Uas),
        DownKind::Antenna => config::DownReason::Antenna(AntennaFault::NegativeFeedLoss),
        DownKind::TxPowerBelowMinimum => config::DownReason::TxPowerBelowMinimum(
            tx_power::ceiling(
                PowerLimits::new(None, None),
                Antenna::new(Dbi::from_whole(5), Db::ZERO).expect("passes A6"),
                Some(Dbm::from_whole(-1)),
            )
            .expect_err("a request below 0 dBm"),
        ),
    }
}

/// The error skein-common's `assess` gives for these files.
fn assessment_error(defaults_toml: &str, node_toml: &str, profiles_json: &str) -> ConfigError {
    config::assess(&Inputs {
        defaults_toml,
        node_toml: Some(node_toml),
        passphrase: None,
        profiles_json,
    })
    .into_config()
    .expect_err("an unreadable configuration")
}

/// An error that `kind` labels, for the tests that compare the two.
fn error_of(kind: ConfigErrorKind) -> ConfigError {
    match kind {
        ConfigErrorKind::Defaults => assessment_error("[node", "", PROFILES_JSON),
        ConfigErrorKind::Node => assessment_error(DEFAULTS_TOML, "[node", PROFILES_JSON),
        ConfigErrorKind::Profiles => assessment_error(DEFAULTS_TOML, "", "{}"),
        ConfigErrorKind::Missing => ConfigError::Missing(Setting::Profile),
        ConfigErrorKind::ProfileNotShipped => ConfigError::ProfileNotShipped(ProfileName::Fcc),
        ConfigErrorKind::Io => ConfigError::Io {
            path: PathBuf::from(NODE_PATH),
            source: io::Error::from(io::ErrorKind::PermissionDenied),
        },
    }
}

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
fn each_down_kind_is_its_reasons_kind_and_check() {
    for &kind in DownKind::VARIANTS {
        let reason = reason_of(kind);
        assert_eq!(DownReason::from(&reason).kind(), kind);
        assert_eq!(kind.to_string(), reason.kind(), "{kind:?}");
        assert_eq!(kind.check(), reason.check(), "{kind:?}");
        assert_eq!(
            DownReason::from(&reason).check(),
            reason.check(),
            "{kind:?}"
        );
    }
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

#[test]
fn each_config_error_kind_is_its_errors_kind() {
    for &kind in ConfigErrorKind::VARIANTS {
        let error = error_of(kind);
        assert_eq!(ConfigErrorKind::from(&error), kind);
        assert_eq!(kind.to_string(), error.kind(), "{kind:?}");
    }
}

#[test]
fn a_config_problem_says_the_error_with_its_sources() {
    let problem = ConfigProblem::from(&error_of(ConfigErrorKind::Io));
    assert_eq!(problem.kind, ConfigErrorKind::Io);
    assert_eq!(
        problem.message,
        "cannot read /persist/skein/node.toml: permission denied"
    );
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
        error: ConfigProblem::from(&error_of(ConfigErrorKind::Node)),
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
#[case::the_node_id(config::MissingItem::NodeId, MissingItem::NodeId)]
#[case::the_mesh_name(config::MissingItem::MeshName, MissingItem::MeshName)]
#[case::no_passphrase_file(
    config::MissingItem::Passphrase(PassphraseProblem::NoFile),
    MissingItem::Passphrase
)]
#[case::a_passphrase_that_is_not_one(
    config::MissingItem::Passphrase(PassphraseProblem::Invalid(
        PassphraseError::NotPrintableAscii
    )),
    MissingItem::Passphrase
)]
fn each_missing_item_of_skein_common_has_its_name(
    #[case] item: config::MissingItem,
    #[case] expected: MissingItem,
) {
    assert_eq!(MissingItem::from(&item), expected);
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
        [MissingItem::NodeId, MissingItem::Passphrase]
    );
}

#[test]
fn a_fresh_node_lacks_every_item_in_order() {
    let assessment = crate::testing::reference_node(None, None);
    let expected = BandState::Down(DownReason::NotProvisioned(missing(MissingItem::VARIANTS)));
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
