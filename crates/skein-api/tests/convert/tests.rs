// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::io;
use std::path::PathBuf;

use rstest::rstest;
use skein_api::radiod::{CheckId, DownKind};
use skein_common::config::{Inputs, NODE_PATH, PassphraseError, PassphraseProblem, Setting};
use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
use skein_common::regulatory::{Band, Mounting, ProfileName};
use skein_common::testing::below_minimum;
use skein_common::tx_power::AntennaFault;
use strum::VariantArray;

use super::*;

/// A reason of the validator's that `kind` labels, for the tests that compare the two.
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
        DownKind::TxPowerBelowMinimum => config::DownReason::TxPowerBelowMinimum(below_minimum()),
    }
}

/// The error the validator's `assess` gives for these files.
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
fn each_down_kind_is_its_reasons_kind_and_check() {
    for &kind in DownKind::VARIANTS {
        let reason = reason_of(kind);
        let check = reason.check().map(<&str>::from);
        assert_eq!(down_reason(&reason).kind(), kind);
        assert_eq!(kind.to_string(), reason.kind(), "{kind:?}");
        assert_eq!(kind.check().map(<&str>::from), check, "{kind:?}");
        assert_eq!(
            down_reason(&reason).check().map(<&str>::from),
            check,
            "{kind:?}"
        );
    }
}

#[test]
fn the_checks_are_the_validators_with_their_names() {
    assert_eq!(
        CheckId::VARIANTS
            .iter()
            .map(<&str>::from)
            .collect::<Vec<_>>(),
        config::CheckId::VARIANTS
            .iter()
            .map(<&str>::from)
            .collect::<Vec<_>>()
    );
}

#[test]
fn each_config_error_kind_is_its_errors_kind() {
    for &kind in ConfigErrorKind::VARIANTS {
        let error = error_of(kind);
        assert_eq!(config_error_kind(&error), kind);
        assert_eq!(kind.to_string(), error.kind(), "{kind:?}");
    }
}

#[test]
fn a_config_problem_says_the_error_with_its_sources() {
    let problem = config_problem(&error_of(ConfigErrorKind::Io));
    assert_eq!(problem.kind, ConfigErrorKind::Io);
    assert_eq!(
        problem.message,
        "cannot read /persist/skein/node.toml: permission denied"
    );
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
fn each_missing_item_of_the_validator_has_its_name(
    #[case] item: config::MissingItem,
    #[case] expected: MissingItem,
) {
    assert_eq!(missing_item(&item), expected);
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
        missing_items(&items).as_slice(),
        [MissingItem::NodeId, MissingItem::Passphrase]
    );
}

#[test]
fn a_fresh_node_lacks_every_item_in_order() {
    let assessment = crate::reference_node(None, None);
    let expected = BandState::Down(DownReason::NotProvisioned(
        MissingItems::try_from(MissingItem::VARIANTS.to_vec()).expect("missing items"),
    ));
    for &band in Band::VARIANTS {
        assert_eq!(assessment.band(band), &expected, "{band}");
    }
}
