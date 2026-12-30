// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::io;
use std::path::PathBuf;

use rstest::rstest;
use serde_json::json;
use skein_common::config::{Inputs, MissingItem, NODE_PATH, Setting};
use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
use skein_common::name::assert_text_forms;
use skein_common::non_empty::NonEmpty;
use skein_common::tx_power::{self, Antenna, AntennaFault, PowerLimits};
use skein_common::units::{Db, Dbi, Dbm};
use strum::VariantArray;

use super::*;

/// A reason that `kind` labels, for the tests that compare the two.
fn reason_of(kind: DownKind) -> DownReason {
    match kind {
        DownKind::Unreadable => DownReason::Unreadable,
        DownKind::DisabledInImage => DownReason::DisabledInImage,
        DownKind::NotProvisioned => {
            DownReason::NotProvisioned(NonEmpty::new(MissingItem::MeshName))
        }
        DownKind::CallsignRequired => DownReason::CallsignRequired,
        DownKind::MountingUnset => DownReason::MountingUnset,
        DownKind::MountingForbids => DownReason::MountingForbids(Mounting::Uas),
        DownKind::Antenna => DownReason::Antenna(AntennaFault::NegativeFeedLoss),
        DownKind::TxPowerBelowMinimum => DownReason::TxPowerBelowMinimum(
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
        assert_eq!(DownKind::from(&reason), kind);
        assert_eq!(kind.to_string(), reason.kind(), "{kind:?}");
        assert_eq!(kind.check(), reason.check(), "{kind:?}");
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
    BandState::Down(DownKind::MountingUnset),
    json!({"state": "down", "reason": "mounting-unset", "check": "A1"})
)]
#[case::down_for_no_check(
    BandState::Down(DownKind::NotProvisioned),
    json!({"state": "down", "reason": "not-provisioned", "check": null})
)]
fn a_band_state_is_written_with_its_reason_and_check_and_parses_back(
    #[case] state: BandState,
    #[case] expected: serde_json::Value,
) {
    assert_eq!(serde_json::to_value(state).ok(), Some(expected.clone()));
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
    json!({"state": "down", "reason": "not-provisioned", "check": "A1"}),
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
    json!({"state": "down", "reason": "not-provisioned"}),
    "missing field `check`"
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
            BandState::Down(DownKind::Unreadable),
            "{band}"
        );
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
