// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the node configuration on the real `defaults.toml` and `profiles.json` written by Nix
//! (fixtures kept equal to the Nix output by `checks.rust-fixtures`).

use std::path::Path;

use proptest::prelude::*;
use rstest::rstest;
use serde_json::Value as Json;
use skein_common::identity::MacAddress;
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{Khz, Mounting, Regdomain, TxLevel};
use skein_common::testing::assert_text_forms;
use skein_common::units::{Db, Dbi, Dbm};
use skein_passphrase::{PassphraseError, PassphraseProblem};
use skein_profiles::fixtures::PROFILES_JSON;
use skein_profiles::testing::{TestLimits, power_limits};
use skein_profiles::{LinkSecurity, LinkSettings, Mesh5Band, Mesh24Band, PowerLimits};
use skein_settings::{
    NodeToml, RadioKey, Section, Setting, SettingsError, SettingsErrorKind, merge_tables,
};
use strum::VariantArray;
use toml::Table;

use super::*;
use crate::chan_seq::PairSequence;
use crate::fixtures::{DEFAULTS_TOML, RADIO_CASES_JSON};
use crate::tx_power::{self, Antenna, AntennaFault, Limit, TxCeiling};

const PASSPHRASE: &[u8] = b"correct horse battery\n";
const MESH: &str = "[mesh]\nname = \"alpha\"\n";
/// The node ID of the test node, set in `node.toml`.
const ID: u8 = 7;
/// `[node]` with only the node ID.
const NODE: &str = "[node]\nid = 7\n";
/// `[node]` with the node ID and `mounting = ground`.
const GROUND: &str = "[node]\nid = 7\nmounting = \"ground\"\n";

fn assess_all(
    defaults: &str,
    node: Option<&str>,
    passphrase: Option<&[u8]>,
    profiles: &str,
) -> Assessment {
    assess(&Inputs {
        defaults_toml: defaults,
        node_toml: node,
        passphrase,
        profiles_json: profiles,
    })
}

fn assess_node(node: Option<&str>, passphrase: Option<&[u8]>) -> Assessment {
    assess_all(DEFAULTS_TOML, node, passphrase, PROFILES_JSON)
}

/// A node with a mesh name and a passphrase, `extra` appended to its `node.toml`.
fn provisioned(extra: &str) -> Assessment {
    assess_node(Some(&format!("{MESH}{extra}")), Some(PASSPHRASE))
}

/// A verdict without its plan, for table tests.
type Outcome = Result<(), DownReason>;

fn outcome<P>(verdict: &BandVerdict<P>) -> Outcome {
    match verdict {
        BandVerdict::Run(_) => Ok(()),
        BandVerdict::Down(reason) => Err(reason.clone()),
    }
}

/// The same reason on both bands.
fn both_down(reason: DownReason) -> (Outcome, Outcome) {
    (Err(reason.clone()), Err(reason))
}

/// Power limits of an EIRP limit of `dbm` alone.
fn eirp_limit(dbm: i16) -> PowerLimits {
    power_limits(TestLimits {
        max_eirp: Some(Dbm::from_whole(dbm)),
        max_conducted: None,
    })
}

/// The reason of a node that lacks `items`.
fn not_provisioned(items: &[MissingItem]) -> DownReason {
    DownReason::NotProvisioned(NonEmpty::try_from_vec(items.to_vec()).expect("at least one item"))
}

/// The A16 reason of a band with these limits, gain (dBi), no feed loss and this request (dBm).
fn below_minimum(limits: PowerLimits, gain: i16, request: Option<i16>) -> DownReason {
    DownReason::TxPowerBelowMinimum(
        tx_power::ceiling_within(
            limits,
            Antenna::new(Dbi::from_whole(gain), Db::ZERO).expect("passes A6"),
            request.map(Dbm::from_whole),
        )
        .expect_err("below 0 dBm"),
    )
}

fn outcomes<M: PlanMesh>(a: &Assessment<M>) -> (Outcome, Outcome) {
    (outcome(&a.mesh24()), outcome(&a.mesh5()))
}

fn preview_all(defaults: &str, node: Option<&str>, profiles: &str) -> Assessment<MeshId> {
    preview(&PreviewInputs {
        defaults_toml: defaults,
        node_toml: node,
        profiles_json: profiles,
    })
}

fn preview_node(node: Option<&str>) -> Assessment<MeshId> {
    preview_all(DEFAULTS_TOML, node, PROFILES_JSON)
}

/// An assessment as far as a preview has it: everything but the passphrase.
#[derive(Debug, PartialEq)]
struct Shown {
    /// The settings, or the kind of the error that keeps both bands down.
    config: Result<Settings, ConfigErrorKind>,
    mesh24: Result<Plain, DownReason>,
    mesh5: Result<Plain, DownReason>,
}

#[derive(Debug, PartialEq)]
struct Settings {
    profile: ProfileName,
    node_id: Option<NodeId>,
    callsign: Option<Callsign>,
    mounting: Option<Mounting>,
    mesh_name: Option<MeshName>,
    sections: Vec<Option<Table>>,
}

/// A running band's plan without its passphrase.
#[derive(Debug, PartialEq)]
struct Plain {
    band: Band,
    node_id: NodeId,
    mac: MacAddress,
    mesh: MeshId,
    link: (Regdomain, LinkSecurity, LinkSettings),
    settings: BandSettings,
    tx_ceiling: TxCeiling,
    frequency: Khz,
    rules: Rules,
}

#[derive(Debug, PartialEq)]
enum Rules {
    Mesh24(Mesh24Band),
    Mesh5 {
        rules: Mesh5Band,
        ground: Ground,
        pairs: PairSequence,
    },
}

fn shown<M: PlanMesh>(a: &Assessment<M>) -> Shown {
    let plain = |plan: BandPlan<'_, M>, rules| {
        let link = plan.link();
        Plain {
            band: plan.band(),
            node_id: plan.node_id(),
            mac: plan.mac(),
            mesh: plan.mesh().id().clone(),
            link: (link.regdomain(), link.security(), link.settings().clone()),
            settings: plan.settings(),
            tx_ceiling: *plan.tx_ceiling(),
            frequency: plan.frequency(),
            rules,
        }
    };
    let verdict = |verdict| match verdict {
        BandVerdict::Run(shown) => Ok(shown),
        BandVerdict::Down(reason) => Err(reason),
    };
    Shown {
        config: a
            .config()
            .map(|config| Settings {
                profile: config.profile(),
                node_id: config.node_id(),
                callsign: config.callsign().cloned(),
                mounting: config.mounting(),
                mesh_name: config.mesh_name().cloned(),
                sections: Section::VARIANTS
                    .iter()
                    .map(|&section| config.node_settings().section(section).cloned())
                    .collect(),
            })
            .map_err(ConfigError::kind),
        mesh24: verdict(
            a.mesh24()
                .map(|plan| plain(plan.band_plan(), Rules::Mesh24(plan.rules().clone()))),
        ),
        mesh5: verdict(a.mesh5().map(|plan| {
            let rules = Rules::Mesh5 {
                rules: plan.rules().clone(),
                ground: plan.ground(),
                pairs: plan.pair_sequence(),
            };
            plain(plan.band_plan(), rules)
        })),
    }
}

/// A node with this `node.toml` and a passphrase.
fn assessed(node: &str) -> Assessment {
    assess_node(Some(node), Some(PASSPHRASE))
}

/// `profiles.json` with `callsignId` set for etsi.
fn callsign_required() -> String {
    let mut profiles: Json = serde_json::from_str(PROFILES_JSON).expect("fixture is JSON");
    profiles["etsi"]["callsignId"] = Json::Bool(true);
    profiles.to_string()
}

/// `profiles.json` with etsi's table allowing mesh5 on `uas` (Nix refuses it, A4).
fn uas_on_mesh5() -> String {
    let mut profiles: Json = serde_json::from_str(PROFILES_JSON).expect("fixture is JSON");
    profiles["etsi"]["mountings"]["uas"]["mesh5"] = Json::Bool(true);
    profiles.to_string()
}

/// `defaults.toml` with `[radio.<band>] <key> = value`.
fn defaults_with(band: &str, key: &str, value: toml::Value) -> String {
    let mut table: Table = toml::from_str(DEFAULTS_TOML).expect("fixture is TOML");
    table["radio"][band]
        .as_table_mut()
        .expect("band table")
        .insert(key.to_owned(), value);
    toml::to_string(&table).expect("serialisable")
}

/// Every verdict row of the plan (05 §5.4, ADR-076, ADR-079), on the fixtures. A preview gives the
/// row what `assess` gives with a valid passphrase.
#[rstest]
#[case::a_fresh_node(
    None,
    None,
    both_down(not_provisioned(&[
        MissingItem::NodeId,
        MissingItem::MeshName,
        MissingItem::Passphrase(PassphraseProblem::NoFile),
    ]))
)]
#[case::a_mesh_name_only(
    Some(MESH.into()),
    None,
    both_down(not_provisioned(&[
        MissingItem::NodeId,
        MissingItem::Passphrase(PassphraseProblem::NoFile),
    ]))
)]
#[case::a_passphrase_only(
    None,
    Some(PASSPHRASE),
    both_down(not_provisioned(&[MissingItem::NodeId, MissingItem::MeshName]))
)]
#[case::a_node_id_only(
    Some(NODE.into()),
    None,
    both_down(not_provisioned(&[
        MissingItem::MeshName,
        MissingItem::Passphrase(PassphraseProblem::NoFile),
    ]))
)]
#[case::a_mesh_name_and_a_passphrase_without_a_node_id(
    Some(format!("{MESH}[node]\nmounting = \"ground\"\n")),
    Some(PASSPHRASE),
    both_down(not_provisioned(&[MissingItem::NodeId]))
)]
#[case::a_node_id_and_a_passphrase_without_a_mesh_name(
    Some(GROUND.into()),
    Some(PASSPHRASE),
    both_down(not_provisioned(&[MissingItem::MeshName]))
)]
#[case::a_short_passphrase(
    Some(format!("{MESH}{GROUND}")),
    Some(b"short".as_slice()),
    both_down(not_provisioned(&[MissingItem::Passphrase(PassphraseProblem::Invalid(
        PassphraseError::WrongLength(5),
    ))]))
)]
#[case::provisioned_with_the_mounting_unset(
    Some(format!("{MESH}{NODE}")),
    Some(PASSPHRASE),
    (Ok(()), Err(DownReason::MountingUnset))
)]
#[case::ground(Some(format!("{MESH}{GROUND}")), Some(PASSPHRASE), (Ok(()), Ok(())))]
#[case::uas(
    Some(format!("{MESH}[node]\nid = 7\nmounting = \"uas\"\n")),
    Some(PASSPHRASE),
    (Ok(()), Err(DownReason::MountingForbids(Mounting::Uas)))
)]
#[case::a_negative_mesh24_gain(
    Some(format!("{MESH}{GROUND}[radio.mesh24]\nantenna_gain_dbi = -1.0\n")),
    Some(PASSPHRASE),
    (Err(DownReason::Antenna(AntennaFault::NegativeGain)), Ok(()))
)]
#[case::a_negative_mesh5_feed_loss(
    Some(format!("{MESH}{GROUND}[radio.mesh5]\nfeed_loss_db = -0.5\n")),
    Some(PASSPHRASE),
    (Ok(()), Err(DownReason::Antenna(AntennaFault::NegativeFeedLoss)))
)]
#[case::both_negative_on_mesh24(
    Some(format!(
        "{MESH}{GROUND}[radio.mesh24]\nantenna_gain_dbi = -1.0\nfeed_loss_db = -1.0\n"
    )),
    Some(PASSPHRASE),
    (Err(DownReason::Antenna(AntennaFault::NegativeGainAndFeedLoss)), Ok(()))
)]
#[case::a_feed_loss_above_3_db_is_clamped_later_not_rejected(
    Some(format!("{MESH}{GROUND}[radio.mesh24]\nfeed_loss_db = 4.5\n")),
    Some(PASSPHRASE),
    (Ok(()), Ok(()))
)]
#[case::provisioning_comes_before_antenna_data(
    Some(format!("{GROUND}[radio.mesh24]\nantenna_gain_dbi = -1.0\n")),
    Some(PASSPHRASE),
    both_down(not_provisioned(&[MissingItem::MeshName]))
)]
#[case::the_mounting_comes_before_antenna_data(
    Some(format!("{MESH}{NODE}[radio.mesh5]\nantenna_gain_dbi = -1.0\n")),
    Some(PASSPHRASE),
    (Ok(()), Err(DownReason::MountingUnset))
)]
// etsi's mesh24 limit, 20 dBm EIRP (05 §3.2): 20 − 21 < 0 dBm (A16).
#[case::an_antenna_gain_above_the_mesh24_eirp_limit(
    Some(format!("{MESH}{GROUND}[radio.mesh24]\nantenna_gain_dbi = 21.0\n")),
    Some(PASSPHRASE),
    (Err(below_minimum(eirp_limit(20), 21, None)), Ok(()))
)]
// etsi's mesh5 limit, 27 dBm EIRP (05 §3.2), with the default 5 dBi (A16).
#[case::a_negative_mesh5_request(
    Some(format!("{MESH}{GROUND}[radio.mesh5]\ntx_power_dbm = -1\n")),
    Some(PASSPHRASE),
    (Ok(()), Err(below_minimum(eirp_limit(27), 5, Some(-1))))
)]
#[case::a6_comes_before_a16(
    Some(format!(
        "{MESH}{GROUND}[radio.mesh24]\nantenna_gain_dbi = 25.0\nfeed_loss_db = -1.0\n"
    )),
    Some(PASSPHRASE),
    (Err(DownReason::Antenna(AntennaFault::NegativeFeedLoss)), Ok(()))
)]
fn every_verdict_row_of_the_plan(
    #[case] node: Option<String>,
    #[case] passphrase: Option<&[u8]>,
    #[case] expected: (Outcome, Outcome),
) {
    let node = node.as_deref();
    assert_eq!(outcomes(&assess_node(node, passphrase)), expected);
    let previewed = preview_node(node);
    assert_eq!(
        shown(&previewed),
        shown(&assess_node(node, Some(PASSPHRASE))),
        "the preview"
    );
    if passphrase == Some(PASSPHRASE) {
        assert_eq!(
            outcomes(&previewed),
            expected,
            "the preview: the row's own verdict"
        );
    }
}

#[rstest]
#[case::a_band_that_runs(BandVerdict::Run(()), VerdictKind::Run, "run")]
#[case::a_band_the_mounting_forbids(
    BandVerdict::Down(DownReason::MountingForbids(Mounting::Uas)),
    VerdictKind::Down(DownReasonKind::MountingForbids),
    "down (mounting-forbids-band)"
)]
#[case::an_unreadable_configuration(
    BandVerdict::Down(DownReason::Unreadable),
    VerdictKind::Down(DownReasonKind::Unreadable),
    "down (config-unreadable)"
)]
fn a_verdict_is_labelled_run_or_down_with_why(
    #[case] verdict: BandVerdict<()>,
    #[case] kind: VerdictKind,
    #[case] label: &str,
) {
    assert_eq!((verdict.kind(), &*verdict.label()), (kind, label));
}

#[rstest]
#[case::a_fresh_node(None, vec![MissingItem::NodeId, MissingItem::MeshName])]
#[case::a_mesh_name_only(Some(MESH.to_owned()), vec![MissingItem::NodeId])]
#[case::a_node_id_only(Some(GROUND.to_owned()), vec![MissingItem::MeshName])]
#[case::a_node_id_and_a_mesh_name(Some(format!("{MESH}{GROUND}")), vec![])]
fn a_preview_assumes_the_passphrase_and_nothing_else(
    #[case] node: Option<String>,
    #[case] missing: Vec<MissingItem>,
) {
    let expected = NonEmpty::try_from_vec(missing)
        .map_or(Ok(()), |items| Err(DownReason::NotProvisioned(items)));
    assert_eq!(
        outcomes(&preview_node(node.as_deref())),
        (expected.clone(), expected)
    );
}

#[rstest]
#[case::no_file(None, PassphraseProblem::NoFile)]
#[case::a_short_passphrase(
    Some(b"short".as_slice()),
    PassphraseProblem::Invalid(PassphraseError::WrongLength(5))
)]
fn a_node_without_a_passphrase_is_not_provisioned(
    #[case] passphrase: Option<&[u8]>,
    #[case] problem: PassphraseProblem,
) {
    let node = format!("{MESH}{GROUND}");
    let missing = not_provisioned(&[MissingItem::Passphrase(problem)]);
    assert_eq!(
        outcomes(&assess_node(Some(&node), passphrase)),
        (Err(missing.clone()), Err(missing))
    );
}

#[test]
fn the_preview_of_a_node_without_a_passphrase_runs() {
    let node = format!("{MESH}{GROUND}");
    let previewed = preview_node(Some(&node));
    let (BandVerdict::Run(mesh24), BandVerdict::Run(mesh5)) =
        (previewed.mesh24(), previewed.mesh5())
    else {
        panic!("both bands run: {:?}", outcomes(&previewed))
    };
    assert_eq!(mesh24.mesh().as_str(), "skein-alpha");
    assert_eq!(mesh5.mesh().as_str(), "skein-alpha");
    // Channel 1 (05 §3.2); "skein-alpha" starts on 100+104 (the chan-seq-v1 golden vector).
    assert_eq!(mesh24.frequency(), Khz::from_mhz(2412));
    assert_eq!(mesh5.frequency(), Khz::from_mhz(5500));
    // 05 §2.3 worked example: 20 − 5 + 0 = 15 dBm.
    let power = mesh24.tx_ceiling().with_card_max(TxLevel::from_dbm(23));
    assert_eq!(
        (power.level(), power.limit()),
        (TxLevel::from_dbm(15), Limit::MaxEirp)
    );
}

#[rstest]
#[case::mesh5_disabled_in_the_image(
    &defaults_with("mesh5", "enabled", false.into()),
    Some(format!("{MESH}{GROUND}")),
    PROFILES_JSON
)]
#[case::a_fresh_node_with_mesh5_disabled(
    &defaults_with("mesh5", "enabled", false.into()),
    None,
    PROFILES_JSON
)]
#[case::a_callsign_required(DEFAULTS_TOML, Some(format!("{MESH}{GROUND}")), &callsign_required())]
#[case::a_callsign_given(
    DEFAULTS_TOML,
    Some(format!("{MESH}{GROUND}callsign = \"IU0XYZ\"\n")),
    &callsign_required()
)]
#[case::uas_whatever_the_table_says(
    DEFAULTS_TOML,
    Some(format!("{MESH}[node]\nid = 7\nmounting = \"uas\"\n")),
    &uas_on_mesh5()
)]
#[case::the_node_id_from_the_image(
    &DEFAULTS_TOML.replacen("[node]\n", "[node]\nid = 3\n", 1),
    Some(MESH.to_owned()),
    PROFILES_JSON
)]
#[case::node_toml_unreadable(DEFAULTS_TOML, Some("[node\n".to_owned()), PROFILES_JSON)]
#[case::a_profile_not_shipped(
    DEFAULTS_TOML,
    Some("[node]\nprofile = \"fcc\"\n".to_owned()),
    PROFILES_JSON
)]
#[case::a_mesh_name_in_the_image(
    &format!("{DEFAULTS_TOML}\n[mesh]\nname = \"alpha\"\n"),
    None,
    PROFILES_JSON
)]
#[case::broken_profiles(DEFAULTS_TOML, None, "{}")]
fn a_preview_reads_the_image_and_the_profiles_as_assess_does(
    #[case] defaults: &str,
    #[case] node: Option<String>,
    #[case] profiles: &str,
) {
    let node = node.as_deref();
    assert_eq!(
        shown(&preview_all(defaults, node, profiles)),
        shown(&assess_all(defaults, node, Some(PASSPHRASE), profiles))
    );
}

#[test]
fn a16_names_the_term_below_0_dbm() {
    let a = provisioned(&format!(
        "{GROUND}[radio.mesh24]\nantenna_gain_dbi = 20.5\nfeed_loss_db = 0.25\n"
    ));
    let BandVerdict::Down(reason) = a.mesh24() else {
        panic!("mesh24 is down")
    };
    assert_eq!(
        (reason.kind(), reason.check()),
        (DownReasonKind::TxPowerBelowMinimum, Some(CheckId::A16))
    );
    let DownReason::TxPowerBelowMinimum(below) = reason else {
        panic!("A16: {reason:?}")
    };
    // 20 − 20.5 + 0.25 = −0.25 dBm.
    assert_eq!(
        (below.term().power(), below.term().limit()),
        (Dbm::from_hundredths(-25), Limit::MaxEirp)
    );
}

#[test]
fn a_band_disabled_in_the_image_stays_down_before_anything_else() {
    let defaults = defaults_with("mesh5", "enabled", false.into());
    let ground = format!("{MESH}{GROUND}");
    let a = assess_all(&defaults, Some(&ground), Some(PASSPHRASE), PROFILES_JSON);
    assert_eq!(outcomes(&a), (Ok(()), Err(DownReason::DisabledInImage)));
    let fresh = assess_all(&defaults, None, None, PROFILES_JSON);
    assert_eq!(outcome(&fresh.mesh5()), Err(DownReason::DisabledInImage));
}

#[test]
fn a_profile_requiring_a_callsign_needs_one_on_both_bands() {
    let profiles = callsign_required();
    let without = assess_all(
        DEFAULTS_TOML,
        Some(&format!("{MESH}{GROUND}")),
        Some(PASSPHRASE),
        &profiles,
    );
    assert_eq!(
        outcomes(&without),
        (
            Err(DownReason::CallsignRequired),
            Err(DownReason::CallsignRequired)
        )
    );
    assert_eq!(DownReason::CallsignRequired.check(), Some(CheckId::A14));
    let with = assess_all(
        DEFAULTS_TOML,
        Some(&format!("{MESH}{GROUND}callsign = \"IU0XYZ\"\n")),
        Some(PASSPHRASE),
        &profiles,
    );
    assert_eq!(outcomes(&with), (Ok(()), Ok(())));
}

#[rstest]
#[case::a_syntax_error(
    assessed("[node\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::an_unknown_section(
    assessed("[radios]\nx = 1\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::an_unknown_key(
    assessed("[node]\nmountng = \"ground\"\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::an_image_only_key(
    assessed("[radio.mesh5]\nenabled = true\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::an_unknown_mounting(
    assessed("[node]\nmounting = \"air\"\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::node_id_0(
    assessed("[node]\nid = 0\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::node_id_255(
    assessed("[node]\nid = 255\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::a_callsign_too_long(
    assessed(&format!("[node]\ncallsign = \"{}\"\n", "x".repeat(33))),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::a_callsign_with_a_tab(
    assessed("[node]\ncallsign = \"a\\tb\"\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::a_mesh_name_too_long(
    assessed(&format!("[mesh]\nname = \"{}\"\n", "m".repeat(27))),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::a_gain_not_a_number(
    assessed("[radio.mesh24]\nantenna_gain_dbi = nan\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::a_gain_as_text(
    assessed("[radio.mesh24]\nantenna_gain_dbi = \"5\"\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::an_unknown_profile(
    assessed("[node]\nprofile = \"nope\"\n"),
    ConfigErrorKind::Settings(SettingsErrorKind::Node)
)]
#[case::a_profile_not_shipped(
    assessed("[node]\nprofile = \"fcc\"\n"),
    ConfigErrorKind::ProfileNotShipped
)]
#[case::a_mesh_name_in_the_image(
    assess_all(
        &format!("{DEFAULTS_TOML}\n[mesh]\nname = \"alpha\"\n"),
        None,
        None,
        PROFILES_JSON,
    ),
    ConfigErrorKind::Settings(SettingsErrorKind::Defaults)
)]
#[case::an_empty_mesh_section_in_the_image(
    assess_all(
        &format!("{DEFAULTS_TOML}\n[mesh]\n"),
        None,
        None,
        PROFILES_JSON,
    ),
    ConfigErrorKind::Settings(SettingsErrorKind::Defaults)
)]
#[case::mesh_as_a_number_in_the_image(
    assess_all(&format!("mesh = 1\n{DEFAULTS_TOML}"), None, None, PROFILES_JSON),
    ConfigErrorKind::Settings(SettingsErrorKind::Defaults)
)]
#[case::mesh_as_an_empty_array_in_the_image(
    assess_all(&format!("mesh = []\n{DEFAULTS_TOML}"), None, None, PROFILES_JSON),
    ConfigErrorKind::Settings(SettingsErrorKind::Defaults)
)]
#[case::an_image_without_a_band_switch(
    assess_all(
        &DEFAULTS_TOML.replacen("enabled = true\n", "", 1),
        None,
        None,
        PROFILES_JSON,
    ),
    ConfigErrorKind::Settings(SettingsErrorKind::Missing)
)]
#[case::broken_profiles(assess_all(DEFAULTS_TOML, None, None, "{}"), ConfigErrorKind::Profiles)]
fn an_unreadable_configuration_keeps_both_bands_down(
    #[case] a: Assessment,
    #[case] kind: ConfigErrorKind,
) {
    assert_eq!(a.config().map(|_| ()).map_err(ConfigError::kind), Err(kind));
    assert_eq!(
        outcomes(&a),
        (Err(DownReason::Unreadable), Err(DownReason::Unreadable))
    );
}

// Each text and whether the node reads it: valid ones, then one per way to be unreadable.
#[rstest]
#[case::an_empty_file(String::new(), true)]
#[case::a_node_id(NODE.to_owned(), true)]
#[case::a_mounting(GROUND.to_owned(), true)]
#[case::a_mesh_name(MESH.to_owned(), true)]
#[case::radio_and_service_sections(
    "[radio.mesh24]\nantenna_gain_dbi = 5.0\n[gateway]\nuplink_enabled = true\n".to_owned(),
    true
)]
#[case::a_datetime_inside_a_service_section("[eud]\nsince = 1979-05-27\n".to_owned(), true)]
#[case::a_syntax_error("[node\n".to_owned(), false)]
#[case::an_unknown_section("[radios]\nx = 1\n".to_owned(), false)]
#[case::an_unknown_key("[node]\nmountng = \"ground\"\n".to_owned(), false)]
#[case::an_image_only_key("[radio.mesh5]\nenabled = true\n".to_owned(), false)]
#[case::node_id_0("[node]\nid = 0\n".to_owned(), false)]
#[case::a_mesh_name_too_long(format!("[mesh]\nname = \"{}\"\n", "m".repeat(27)), false)]
#[case::a_gain_not_a_number("[radio.mesh24]\nantenna_gain_dbi = nan\n".to_owned(), false)]
#[case::an_unknown_profile("[node]\nprofile = \"nope\"\n".to_owned(), false)]
fn node_toml_accepts_what_the_node_can_read_and_nothing_else(
    #[case] text: String,
    #[case] readable: bool,
) {
    let assessed = assess_node(Some(&text), Some(PASSPHRASE));
    let node_unreadable = matches!(
        assessed.config(),
        Err(ConfigError::Settings(SettingsError::Node(_)))
    );
    assert_eq!(!node_unreadable, readable, "assess");
    match NodeToml::parse(text.clone()) {
        Ok(node_toml) => {
            assert!(readable, "NodeToml accepted an unreadable file");
            assert_eq!(node_toml.as_str(), text);
        }
        Err(error) => {
            assert!(!readable, "NodeToml refused a readable file");
            assert_eq!(error.kind(), SettingsErrorKind::Node);
        }
    }
}

#[test]
fn node_toml_leaves_the_checks_that_need_the_image_to_assess() {
    // A profile the image does not ship parses, but the node cannot run it.
    let text = "[node]\nprofile = \"fcc\"\n";
    assert!(NodeToml::parse(text.to_owned()).is_ok());
    let assessed = assess_node(Some(text), Some(PASSPHRASE));
    assert_eq!(
        assessed.config().map(|_| ()).map_err(ConfigError::kind),
        Err(ConfigErrorKind::ProfileNotShipped)
    );
}

#[test]
fn a_node_toml_error_points_into_the_text_and_keeps_its_cause() {
    let text = "[node]\nid = 7\nmountng = \"ground\"\n";
    let error = NodeToml::parse(text.to_owned()).expect_err("unknown key");
    let span = error.span().expect("the parser knows where");
    assert_eq!(&text[span], "mountng", "the span covers the unknown key");
    assert!(error.message().contains("mountng"), "{}", error.message());
    assert!(
        !error.message().contains("line"),
        "message without position: {}",
        error.message()
    );
    assert!(std::error::Error::source(&error).is_some());
}

// Each case, the text, the array (where the error points) and the message. A section that is a
// struct names itself; a service section is a raw table, refused with toml's own message.
#[rstest]
#[case::node(
    "node = [7, \"IU0XYZ\", \"etsi\", \"ground\"]\n",
    "[7, \"IU0XYZ\", \"etsi\", \"ground\"]",
    "invalid type: sequence, expected the [node] table"
)]
#[case::an_array_of_node_tables(
    "[[node]]\nid = 7\n",
    "[[node]]",
    "invalid type: sequence, expected the [node] table"
)]
#[case::mesh(
    "mesh = [\"alpha\"]\n",
    "[\"alpha\"]",
    "invalid type: sequence, expected the [mesh] table"
)]
#[case::radio(
    "radio = [{}, {}]\n",
    "[{}, {}]",
    "invalid type: sequence, expected the [radio] table"
)]
#[case::a_band(
    "radio.mesh24 = [3.0, 0.0, 17]\n",
    "[3.0, 0.0, 17]",
    "invalid type: sequence, expected the [radio.mesh24] table"
)]
#[case::a_band_in_an_inline_table(
    "radio = { mesh5 = [3.0, 0.0, 17] }\n",
    "[3.0, 0.0, 17]",
    "invalid type: sequence, expected the [radio.mesh5] table"
)]
#[case::an_array_of_band_tables(
    "[[radio.mesh5]]\nantenna_gain_dbi = 3.0\n",
    "[[radio.mesh5]]",
    "invalid type: sequence, expected the [radio.mesh5] table"
)]
#[case::a_service_section(
    "gateway = [true]\n",
    "[true]",
    "invalid type: sequence, expected a map"
)]
#[case::an_array_of_service_tables(
    "[[eud]]\nnmea = true\n",
    "[[eud]]",
    "invalid type: sequence, expected a map"
)]
fn a_section_written_as_an_array_in_node_toml_is_refused_at_the_array(
    #[case] text: &str,
    #[case] array: &str,
    #[case] message: &str,
) {
    let parsed = NodeToml::parse(text.to_owned()).expect_err("an array");
    let assessed = assess_node(Some(text), Some(PASSPHRASE));
    let Err(ConfigError::Settings(SettingsError::Node(read))) = assessed.config() else {
        panic!("{:?}", assessed.config().err());
    };
    for error in [&parsed, read] {
        assert_eq!(error.kind(), SettingsErrorKind::Node);
        assert_eq!(error.message(), message);
        assert_eq!(error.span().map(|span| &text[span]), Some(array));
    }
}

#[rstest]
#[case::node(
    "node = [7, \"IU0XYZ\", \"etsi\", \"ground\"]\n",
    "[7, \"IU0XYZ\", \"etsi\", \"ground\"]",
    "invalid type: sequence, expected the [node] table"
)]
#[case::radio(
    "radio = [{}, {}]\n",
    "[{}, {}]",
    "invalid type: sequence, expected the [radio] table"
)]
#[case::a_band(
    "radio.mesh24 = [true, 5.0, 0.0, 17]\n",
    "[true, 5.0, 0.0, 17]",
    "invalid type: sequence, expected the [radio.mesh24] table"
)]
#[case::mesh_which_the_image_never_has(
    "mesh = []\n",
    "[]",
    "invalid type: sequence, expected unit"
)]
#[case::a_service_section(
    "cot = [\"protobuf\"]\n",
    "[\"protobuf\"]",
    "invalid type: sequence, expected a map"
)]
fn a_section_written_as_an_array_in_defaults_toml_is_refused_at_the_array(
    #[case] text: &str,
    #[case] array: &str,
    #[case] message: &str,
) {
    let assessed = assess_all(text, None, None, PROFILES_JSON);
    let Err(error @ ConfigError::Settings(SettingsError::Defaults(cause))) = assessed.config()
    else {
        panic!("{:?}", assessed.config().err());
    };
    assert_eq!(
        error.kind(),
        ConfigErrorKind::Settings(SettingsErrorKind::Defaults)
    );
    assert_eq!(cause.message(), message);
    assert_eq!(cause.span().map(|span| &text[span]), Some(array));
}

/// The sections of `node.toml` that are structs, by their keys. `defaults.toml` has them all but
/// `mesh` (ADR-076).
const STRUCT_SECTIONS: [&str; 5] = ["node", "mesh", "radio", "radio.mesh24", "radio.mesh5"];

/// The keys of `structs`, then of every service section.
fn section_keys<'a>(structs: impl Iterator<Item = &'a str>) -> Vec<String> {
    structs
        .map(str::to_owned)
        .chain(Section::VARIANTS.iter().map(ToString::to_string))
        .collect()
}

// Each form of a TOML datetime, as every section's value: refused at the value, the section named.
#[rstest]
#[case::an_offset_date_time("1979-05-27T07:32:00Z")]
#[case::a_local_date_time("1979-05-27T07:32:00")]
#[case::a_local_date("1979-05-27")]
#[case::a_local_time("07:32:00")]
fn a_section_written_as_a_datetime_in_node_toml_is_refused_at_the_datetime(#[case] datetime: &str) {
    for key in section_keys(STRUCT_SECTIONS.into_iter()) {
        let text = format!("{key} = {datetime}\n");
        let parsed = NodeToml::parse(text.clone()).expect_err("a datetime");
        let assessed = assess_node(Some(&text), Some(PASSPHRASE));
        let Err(ConfigError::Settings(SettingsError::Node(read))) = assessed.config() else {
            panic!("{key}: {:?}", assessed.config().err());
        };
        for error in [&parsed, read] {
            assert_eq!(error.kind(), SettingsErrorKind::Node, "{key}");
            assert_eq!(
                error.message(),
                format!("invalid type: datetime, expected the [{key}] table"),
            );
            assert_eq!(
                error.span().map(|span| &text[span]),
                Some(datetime),
                "{key}"
            );
        }
    }
}

#[rstest]
#[case::an_offset_date_time("1979-05-27T07:32:00Z")]
#[case::a_local_date_time("1979-05-27T07:32:00")]
#[case::a_local_date("1979-05-27")]
#[case::a_local_time("07:32:00")]
fn a_section_written_as_a_datetime_in_defaults_toml_is_refused_at_the_datetime(
    #[case] datetime: &str,
) {
    let structs = STRUCT_SECTIONS.into_iter().filter(|&key| key != "mesh");
    for key in section_keys(structs) {
        let text = format!("{key} = {datetime}\n");
        let assessed = assess_all(&text, None, None, PROFILES_JSON);
        let Err(error @ ConfigError::Settings(SettingsError::Defaults(cause))) = assessed.config()
        else {
            panic!("{key}: {:?}", assessed.config().err());
        };
        assert_eq!(
            error.kind(),
            ConfigErrorKind::Settings(SettingsErrorKind::Defaults),
            "{key}"
        );
        assert_eq!(
            cause.message(),
            format!("invalid type: datetime, expected the [{key}] table"),
        );
        assert_eq!(
            cause.span().map(|span| &text[span]),
            Some(datetime),
            "{key}"
        );
    }
}

// Each case, the text, where the error points and the message: only an array is refused by the
// section, every other error is the derived reading's own.
#[rstest]
#[case::a_band_as_a_number(
    "radio.mesh24 = 1\n",
    "1",
    "invalid type: integer `1`, expected struct BandSection"
)]
#[case::mesh_as_text(
    "mesh = \"alpha\"\n",
    "\"alpha\"",
    "invalid type: string \"alpha\", expected struct MeshSection"
)]
#[case::an_unknown_key_of_an_inline_band(
    "radio = { mesh5 = { enabled = true } }\n",
    "enabled",
    "unknown field `enabled`, expected one of `antenna_gain_dbi`, `feed_loss_db`, \
     `tx_power_dbm`"
)]
#[case::a_value_out_of_range_in_an_inline_node(
    "node = { id = 300 }\n",
    "300",
    "node ID must be 1–254, got 300"
)]
fn a_section_of_any_other_form_keeps_serdes_error(
    #[case] text: &str,
    #[case] at: &str,
    #[case] message: &str,
) {
    let error = NodeToml::parse(text.to_owned()).expect_err("not a section");
    assert_eq!(error.message(), message);
    assert_eq!(error.span().map(|span| &text[span]), Some(at));
}

#[test]
fn the_nodes_own_reading_of_node_toml_fails_with_the_same_error() {
    let text = "[node]\nid = 7\nmountng = \"ground\"\n";
    let assessed = assess_node(Some(text), Some(PASSPHRASE));
    let Err(ConfigError::Settings(SettingsError::Node(error))) = assessed.config() else {
        panic!("node.toml is unreadable: {:?}", assessed.config().err());
    };
    let span = error.span().expect("the parser knows where");
    assert_eq!(&text[span], "mountng");
    let config_error = assessed.config().expect_err("unreadable");
    assert_eq!(
        config_error.kind(),
        ConfigErrorKind::Settings(SettingsErrorKind::Node)
    );
    // The node.toml error's own text, once, then its cause.
    assert_eq!(config_error.to_string(), "node.toml is not valid");
    let cause = std::error::Error::source(config_error).expect("the parser's error");
    assert!(cause.to_string().contains("mountng"), "{cause}");
}

/// The passphrase file of the `Debug` tests.
const SECRET_FILE: &[u8] = b"zebra quartz plinth\n";

/// Inputs of placeholder texts and this passphrase file.
fn placeholders(passphrase: Option<&[u8]>) -> Inputs<'_> {
    Inputs {
        defaults_toml: "defaults text",
        node_toml: Some("node text"),
        passphrase,
        profiles_json: "profiles text",
    }
}

#[rstest]
#[case::debug(format!("{:?}", placeholders(Some(SECRET_FILE))), "passphrase:Some(<redacted>)")]
#[case::alternate_debug(
    format!("{:#?}", placeholders(Some(SECRET_FILE))),
    "passphrase:Some(<redacted>,)"
)]
#[case::debug_of_a_fresh_node(format!("{:?}", placeholders(None)), "passphrase:None")]
fn the_inputs_debug_output_hides_the_passphrase_and_shows_the_rest(
    #[case] shown: String,
    #[case] passphrase: &str,
) {
    let secret = std::str::from_utf8(SECRET_FILE)
        .expect("ASCII")
        .trim_end_matches('\n');
    // A derived `Debug` shows a byte slice as decimals, one per line with `{:#?}`: compared
    // without whitespace, both forms show this list.
    let squeeze = |text: &str| text.split_whitespace().collect::<String>();
    let decimals = squeeze(&format!("{:?}", secret.as_bytes()));
    let decimals = decimals.trim_start_matches('[').trim_end_matches(']');
    assert!(!shown.contains(secret), "{shown}");
    assert!(!squeeze(&shown).contains(decimals), "{shown}");
    assert!(squeeze(&shown).contains(passphrase), "{shown}");
    for field in ["\"defaults text\"", "\"node text\"", "\"profiles text\""] {
        assert!(shown.contains(field), "{field} in {shown}");
    }
}

#[test]
fn config_errors_keep_their_cause() {
    let a = assess_node(Some("[node\n"), None);
    let error = a.config().expect_err("syntax error");
    assert!(std::error::Error::source(error).is_some());
}

#[test]
fn radio_cases_of_the_nix_checks_give_the_same_verdict() {
    let cases: Vec<Json> = serde_json::from_str(RADIO_CASES_JSON).expect("fixture is JSON");
    assert_ne!(cases, Vec::<Json>::new(), "the fixture has cases");
    let ground = format!("{MESH}{GROUND}");
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let expect: Vec<&str> = case["expect"]
            .as_array()
            .expect("expect")
            .iter()
            .map(|id| id.as_str().expect("check ID"))
            .collect();
        // A band reports the first failing check (DownReason order: A6 before A16).
        let failing = [CheckId::A6, CheckId::A16]
            .into_iter()
            .find(|id| expect.contains(&id.to_string().as_str()));
        let mut defaults: Table = toml::from_str(DEFAULTS_TOML).expect("fixture is TOML");
        let mut touched = Vec::new();
        // node.toml key names (ADR-085): the cases merge into [radio.<band>] as they are.
        for (band, values) in case["radio"].as_object().expect("radio") {
            for (key, value) in values.as_object().expect("band values") {
                let value = toml::Value::Float(value.as_f64().expect("number"));
                defaults["radio"][band.as_str()]
                    .as_table_mut()
                    .expect("band")
                    .insert(key.clone(), value);
            }
            touched.push(band.parse::<Band>().expect("band name"));
        }
        let defaults = toml::to_string(&defaults).expect("serialisable");
        let a = assess_all(&defaults, Some(&ground), Some(PASSPHRASE), PROFILES_JSON);
        for &band in Band::VARIANTS {
            let verdict = match band {
                Band::Mesh24 => outcome(&a.mesh24()),
                Band::Mesh5 => outcome(&a.mesh5()),
            };
            let expected = failing.filter(|_| touched.contains(&band));
            assert_eq!(
                verdict.as_ref().err().and_then(DownReason::check),
                expected,
                "{name}: {band}"
            );
            if expected.is_none() {
                assert_eq!(verdict, Ok(()), "{name}: {band}");
            }
        }
    }
}

#[test]
fn a_running_band_carries_the_mesh_and_the_merged_settings() {
    let a = provisioned(&format!(
        "{GROUND}[radio.mesh5]\nantenna_gain_dbi = 8.0\ntx_power_dbm = 17\n"
    ));
    let BandVerdict::Run(mesh5) = a.mesh5() else {
        panic!("mesh5 runs")
    };
    assert_eq!(mesh5.node_id().get(), ID);
    assert_eq!(mesh5.mesh().id().as_str(), "skein-alpha");
    assert_eq!(
        mesh5.mesh().passphrase().expose_secret(),
        "correct horse battery"
    );
    assert_eq!(mesh5.settings().antenna_gain(), Dbi::from_whole(8));
    assert_eq!(mesh5.settings().feed_loss(), Db::ZERO, "default kept");
    assert_eq!(mesh5.settings().tx_request(), Some(Dbm::from_whole(17)));
    // 27 − 8 + 0 = 19 dBm EIRP term; the 17 dBm request is lower.
    let bound = mesh5.tx_ceiling().bound().expect("etsi limits mesh5");
    assert_eq!(
        (bound.power(), bound.limit()),
        (Dbm::from_whole(17), Limit::Requested)
    );
    assert_eq!(mesh5.rules().pairs().count().get(), 3);
    // The golden vector for "skein-alpha" (tools/chan-seq-reference): 100+104, 132+136, 108+112.
    let order: Vec<String> = mesh5
        .pair_sequence()
        .iter()
        .map(|p| p.to_string())
        .collect();
    assert_eq!(order, ["100+104", "132+136", "108+112"]);
    let BandVerdict::Run(mesh24) = a.mesh24() else {
        panic!("mesh24 runs")
    };
    assert_eq!(mesh24.node_id().get(), ID);
    assert_eq!(
        mesh24.settings().antenna_gain(),
        Dbi::from_whole(5),
        "default"
    );
    // 05 §2.3 worked example: 20 − 5 + 0 = 15 dBm.
    let power = mesh24.tx_ceiling().with_card_max(TxLevel::from_dbm(23));
    assert_eq!(
        (power.level(), power.limit(), power.eirp_estimate()),
        (TxLevel::from_dbm(15), Limit::MaxEirp, Dbm::from_whole(20))
    );
    assert_eq!(mesh24.rules().channel().number(), 1);
    // Both bands carry what the profile sets for the link (the etsi fixture).
    for link in [mesh24.link(), mesh5.link()] {
        assert_eq!(link.regdomain().as_str(), "IT");
        assert_eq!(link.security(), LinkSecurity::Sae);
        assert_eq!(link.settings().beacon_interval().count().get(), 200);
        assert_eq!(link.settings().rssi_threshold(Band::Mesh5).dbm(), -82);
    }

    let config = a.config().expect("readable");
    assert_eq!(config.profile(), ProfileName::Etsi);
    assert_eq!(config.mounting(), Some(Mounting::Ground));
    assert_eq!(config.mesh_name().map(MeshName::as_str), Some("alpha"));
    assert_eq!(config.node_id().map(NodeId::get), Some(ID));
}

#[test]
fn both_bands_and_a_cloned_configuration_share_one_passphrase() {
    let a = provisioned(GROUND);
    let (BandVerdict::Run(mesh24), BandVerdict::Run(mesh5)) = (a.mesh24(), a.mesh5()) else {
        panic!("both bands run")
    };
    let cloned = a.config().expect("readable").clone();
    let BandVerdict::Run(cloned_mesh5) = cloned.mesh5() else {
        panic!("mesh5 runs")
    };
    let held = mesh24.mesh().passphrase();
    for (what, other) in [
        ("mesh5", mesh5.mesh().passphrase()),
        ("the clone's mesh5", cloned_mesh5.mesh().passphrase()),
    ] {
        assert!(std::ptr::eq(held, other), "{what} holds a copy");
    }
}

#[rstest]
#[case::mesh24(Band::Mesh24, "02:73:00:07:00:24")]
#[case::mesh5(Band::Mesh5, "02:73:00:07:00:05")]
fn a_band_plans_mac_is_its_mesh_interfaces_of_04_section_9(#[case] band: Band, #[case] mac: &str) {
    let a = provisioned(GROUND);
    let BandVerdict::Run(plan) = a.band(band) else {
        panic!("{band} runs")
    };
    assert_eq!(plan.mac().to_string(), mac);
}

#[test]
fn each_band_plan_shows_what_the_band_plan_has() {
    let a = provisioned(GROUND);
    let (BandVerdict::Run(mesh24), BandVerdict::Run(mesh5)) = (a.mesh24(), a.mesh5()) else {
        panic!("both bands run")
    };
    // Channel 1 (05 §3.2): 2412 MHz. "skein-alpha" starts on 100+104 (the chan-seq-v1 golden
    // vector): channel 100's centre, 5500 MHz.
    assert_eq!(mesh24.frequency(), Khz::from_mhz(2412));
    assert_eq!(mesh5.frequency(), Khz::from_mhz(5500));
    assert_eq!(mesh5.ground().mounting(), Mounting::Ground);
    for &band in Band::VARIANTS {
        let BandVerdict::Run(plan) = a.band(band) else {
            panic!("{band} runs")
        };
        let (node_id, mesh, settings, ceiling, frequency) = match band {
            Band::Mesh24 => (
                mesh24.node_id(),
                mesh24.mesh(),
                mesh24.settings(),
                mesh24.tx_ceiling(),
                mesh24.frequency(),
            ),
            Band::Mesh5 => (
                mesh5.node_id(),
                mesh5.mesh(),
                mesh5.settings(),
                mesh5.tx_ceiling(),
                mesh5.frequency(),
            ),
        };
        assert_eq!(plan.band(), band);
        assert_eq!(plan.node_id(), node_id, "{band}");
        assert_eq!(plan.mesh().id(), mesh.id(), "{band}");
        assert_eq!(plan.settings(), settings, "{band}");
        assert_eq!(plan.tx_ceiling(), ceiling, "{band}");
        assert_eq!(plan.frequency(), frequency, "{band}");
        assert_eq!(plan.link().regdomain().as_str(), "IT", "{band}");
    }
    let down = provisioned(NODE);
    assert!(matches!(
        down.band(Band::Mesh5),
        BandVerdict::Down(DownReason::MountingUnset)
    ));
    let unreadable = assess_all(DEFAULTS_TOML, None, None, "{}");
    for &band in Band::VARIANTS {
        assert!(matches!(
            unreadable.band(band),
            BandVerdict::Down(DownReason::Unreadable)
        ));
    }
}

/// A band's plan is `Copy` whatever it has of the mesh, which it holds by reference.
const _: () = {
    const fn copy<T: Copy>() {}
    copy::<BandPlan<'static>>();
    copy::<BandPlan<'static, MeshId>>();
};

#[test]
fn a_uas_node_never_runs_mesh5_whatever_the_profile_table_says() {
    // Nix refuses such a profile (A4); the validator does not rely on it (05 §5 step 3).
    let profiles = uas_on_mesh5();
    let uas = format!("{MESH}[node]\nid = 7\nmounting = \"uas\"\n");
    let a = assess_all(DEFAULTS_TOML, Some(&uas), Some(PASSPHRASE), &profiles);
    assert_eq!(
        outcomes(&a),
        (Ok(()), Err(DownReason::MountingForbids(Mounting::Uas)))
    );
}

/// A4 for `mesh24` (05 §5.4): with a mounting, its own class's entry of the profile's table
/// decides, whatever the other class's says; without one, the band runs.
#[rstest]
#[case::ground_forbidden(
    Some(Mounting::Ground),
    (false, true),
    Err(DownReason::MountingForbids(Mounting::Ground))
)]
#[case::ground_allowed_where_uas_is_not(Some(Mounting::Ground), (true, false), Ok(()))]
#[case::uas_forbidden(
    Some(Mounting::Uas),
    (true, false),
    Err(DownReason::MountingForbids(Mounting::Uas))
)]
#[case::uas_allowed_where_ground_is_not(Some(Mounting::Uas), (false, true), Ok(()))]
#[case::unset(None, (false, false), Ok(()))]
fn the_profile_table_decides_mesh24_for_a_mounted_node(
    #[case] mounting: Option<Mounting>,
    #[case] (ground, uas): (bool, bool),
    #[case] mesh24: Outcome,
) {
    let mut profiles: Json = serde_json::from_str(PROFILES_JSON).expect("fixture is JSON");
    profiles["etsi"]["mountings"]["ground"]["mesh24"] = Json::Bool(ground);
    profiles["etsi"]["mountings"]["uas"]["mesh24"] = Json::Bool(uas);
    let node = match mounting {
        Some(mounting) => format!("{MESH}[node]\nid = 7\nmounting = \"{mounting}\"\n"),
        None => format!("{MESH}{NODE}"),
    };
    let a = assess_all(
        DEFAULTS_TOML,
        Some(&node),
        Some(PASSPHRASE),
        &profiles.to_string(),
    );
    assert_eq!(outcome(&a.mesh24()), mesh24);
}

#[test]
fn the_profile_table_still_decides_for_ground_nodes() {
    let mut profiles: Json = serde_json::from_str(PROFILES_JSON).expect("fixture is JSON");
    profiles["etsi"]["mountings"]["ground"]["mesh5"] = Json::Bool(false);
    let a = assess_all(
        DEFAULTS_TOML,
        Some(&format!("{MESH}{GROUND}")),
        Some(PASSPHRASE),
        &profiles.to_string(),
    );
    assert_eq!(
        outcomes(&a),
        (Ok(()), Err(DownReason::MountingForbids(Mounting::Ground)))
    );
}

#[test]
fn a_node_toml_tells_its_mounting_and_sections() {
    let toml = NodeToml::parse(
        "[node]\nmounting = \"uas\"\n[gateway]\nuplink_enabled = true\n".to_owned(),
    )
    .expect("valid");
    assert_eq!(toml.mounting(), Some(Mounting::Uas));
    let gateway = toml.section(Section::Gateway).expect("gateway section");
    assert_eq!(
        gateway.get("uplink_enabled"),
        Some(&toml::Value::Boolean(true))
    );
    assert_eq!(toml.section(Section::Cot), None);
    let empty = NodeToml::parse(String::new()).expect("valid");
    assert_eq!(empty.mounting(), None);
    assert_eq!(
        empty,
        NodeToml::parse(String::new()).expect("valid"),
        "equal texts"
    );
}

/// `defaults.toml` with the node ID `id`.
fn image_with_node_id(id: u8) -> String {
    DEFAULTS_TOML.replacen("[node]\n", &format!("[node]\nid = {id}\n"), 1)
}

#[rstest]
#[case::the_image_only(image_with_node_id(3), MESH.to_owned(), Some(3))]
#[case::node_toml_wins(image_with_node_id(3), format!("{MESH}{NODE}"), Some(ID))]
#[case::node_toml_only(DEFAULTS_TOML.to_owned(), format!("{MESH}{NODE}"), Some(ID))]
#[case::neither(DEFAULTS_TOML.to_owned(), MESH.to_owned(), None)]
fn the_node_id_comes_from_node_toml_else_the_image(
    #[case] defaults: String,
    #[case] node: String,
    #[case] expected: Option<u8>,
) {
    let a = assess_all(&defaults, Some(&node), Some(PASSPHRASE), PROFILES_JSON);
    let config = a.config().expect("readable");
    assert_eq!(config.node_id().map(NodeId::get), expected);
    let mesh24 = match a.mesh24() {
        BandVerdict::Run(plan) => Ok(plan.node_id().get()),
        BandVerdict::Down(reason) => Err(reason),
    };
    let expected = expected.ok_or_else(|| not_provisioned(&[MissingItem::NodeId]));
    assert_eq!(mesh24, expected);
}

#[test]
fn service_sections_merge_deeply_and_overrides_win() {
    let defaults = format!("{DEFAULTS_TOML}\n[gateway.nested]\nkeep = 1\nchange = 1\n");
    let node = format!(
        "{MESH}[cot]\nformat = \"xml\"\n[gateway]\nhealth_targets = [\"10.0.0.1\"]\n[gateway.nested]\nchange = 2\n"
    );
    let a = assess_all(&defaults, Some(&node), Some(PASSPHRASE), PROFILES_JSON);
    let config = a.config().expect("readable");
    let cot = config.node_settings().section(Section::Cot).expect("cot");
    assert_eq!(cot["format"].as_str(), Some("xml"));
    let gateway = config
        .node_settings()
        .section(Section::Gateway)
        .expect("gateway");
    assert_eq!(
        gateway["bandwidth"].as_str(),
        Some("10mbit/10mbit"),
        "default kept"
    );
    assert_eq!(
        gateway["health_targets"].as_array().map(Vec::len),
        Some(1),
        "array replaced"
    );
    assert_eq!(gateway["nested"]["keep"].as_integer(), Some(1));
    assert_eq!(gateway["nested"]["change"].as_integer(), Some(2));
    assert!(
        config.node_settings().section(Section::Ptt).is_none(),
        "in neither file"
    );
}

#[rstest]
#[case::nothing_over_nothing("", "", "")]
#[case::a_key_kept("a = 1\n", "", "a = 1\n")]
#[case::a_key_added("a = 1\n", "b = 2\n", "a = 1\nb = 2\n")]
#[case::a_value_replaced("a = 1\n", "a = 2\n", "a = 2\n")]
#[case::an_array_replaced("a = [1, 2]\n", "a = [3]\n", "a = [3]\n")]
#[case::nested_tables_merged(
    "t.keep = 1\nt.change = 1\nt.u.deep = 1\n",
    "t.change = 2\nt.u.new = 2\n",
    "t.keep = 1\nt.change = 2\nt.u.deep = 1\nt.u.new = 2\n"
)]
#[case::a_table_over_a_value("t = 1\n", "t.a = 2\n", "t.a = 2\n")]
#[case::a_value_over_a_table("t.a = 1\n", "t = 2\n", "t = 2\n")]
fn tables_merge_key_by_key_and_every_other_value_is_replaced_whole(
    #[case] base: &str,
    #[case] overrides: &str,
    #[case] expected: &str,
) {
    let table = |text: &str| text.parse::<Table>().expect("test TOML");
    assert_eq!(merge_tables(table(base), table(overrides)), table(expected));
}

#[test]
fn load_treats_missing_operator_files_as_a_fresh_node() {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = tmp.path();
    std::fs::write(dir.join("defaults.toml"), DEFAULTS_TOML).expect("write");
    std::fs::write(dir.join("profiles.json"), PROFILES_JSON).expect("write");
    let paths = Paths {
        defaults: dir.join("defaults.toml"),
        node: dir.join("node.toml"),
        passphrase: dir.join("mesh-passphrase"),
        profiles: dir.join("profiles.json"),
    };
    let fresh = load(&paths);
    assert_eq!(
        outcome(&fresh.assessment().mesh24()),
        Err(not_provisioned(&[
            MissingItem::NodeId,
            MissingItem::MeshName,
            MissingItem::Passphrase(PassphraseProblem::NoFile)
        ]))
    );
    let broken = load(&Paths {
        defaults: dir.join("missing.toml"),
        ..paths
    });
    assert_eq!(
        broken
            .assessment()
            .config()
            .map(|_| ())
            .map_err(ConfigError::kind),
        Err(ConfigErrorKind::Settings(SettingsErrorKind::Io))
    );
}

/// What a case's `node.toml` is.
#[derive(Debug, Clone, Copy)]
enum NodeOnDisk {
    /// None: a fresh node.
    Absent,
    /// A file with these bytes.
    Bytes(&'static [u8]),
    /// A directory, which exists and does not read as a file.
    Directory,
}

/// Whether a case's `defaults.toml` is there.
#[derive(Debug, Clone, Copy)]
enum DefaultsFile {
    Present,
    Absent,
}

/// ADR-182 item 4: `load` takes `node.toml`'s revision from the bytes it assesses, read once. A
/// `node.toml` that was read has one whatever its bytes hold, so a client can replace one that does
/// not parse with `If-Match`; one that cannot be read has none, and is told from none at all
/// (#950, ADR-222's `Current`).
#[rstest]
#[case::absent(NodeOnDisk::Absent, DefaultsFile::Present, NodeFile::Absent, Ok(()))]
#[case::valid(NodeOnDisk::Bytes(b"[node]\nid = 7\n"), DefaultsFile::Present, NodeFile::Read(Revision::of(b"[node]\nid = 7\n")), Ok(()))]
#[case::not_utf8(
    NodeOnDisk::Bytes(b"[node]\nid = \xff\n"),
    DefaultsFile::Present,
    NodeFile::Read(Revision::of(b"[node]\nid = \xff\n")),
    Err(UNREADABLE)
)]
#[case::not_toml(
    NodeOnDisk::Bytes(b"[node"),
    DefaultsFile::Present,
    NodeFile::Read(Revision::of(b"[node")),
    Err(ConfigErrorKind::Settings(SettingsErrorKind::Node))
)]
#[case::defaults_unreadable(
    NodeOnDisk::Bytes(b"[node]\nid = 7\n"),
    DefaultsFile::Absent,
    NodeFile::Read(Revision::of(b"[node]\nid = 7\n")),
    Err(UNREADABLE)
)]
#[case::unreadable(
    NodeOnDisk::Directory,
    DefaultsFile::Present,
    NodeFile::Unreadable,
    Err(UNREADABLE)
)]
fn load_takes_node_tomls_revision_from_the_bytes_it_reads(
    #[case] node: NodeOnDisk,
    #[case] defaults: DefaultsFile,
    #[case] found: NodeFile,
    #[case] config: Result<(), ConfigErrorKind>,
) {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = tmp.path();
    std::fs::write(dir.join("profiles.json"), PROFILES_JSON).expect("write");
    match defaults {
        DefaultsFile::Present => {
            std::fs::write(dir.join("defaults.toml"), DEFAULTS_TOML).expect("write");
        }
        DefaultsFile::Absent => {}
    }
    let node_path = match node {
        NodeOnDisk::Absent => dir.join("node.toml"),
        NodeOnDisk::Bytes(bytes) => {
            std::fs::write(dir.join("node.toml"), bytes).expect("write");
            dir.join("node.toml")
        }
        NodeOnDisk::Directory => dir.to_owned(),
    };
    let loaded = load(&Paths {
        defaults: dir.join("defaults.toml"),
        node: node_path,
        passphrase: dir.join("mesh-passphrase"),
        profiles: dir.join("profiles.json"),
    });
    assert_eq!(loaded.node_file(), found);
    assert_eq!(
        loaded
            .assessment()
            .config()
            .map(|_| ())
            .map_err(ConfigError::kind),
        config
    );
}

/// A file that cannot be read, whichever.
const UNREADABLE: ConfigErrorKind = ConfigErrorKind::Settings(SettingsErrorKind::Io);

/// The paths of the reference node's files in `dir`, its defaults and profiles written and its
/// `node.toml` holding `node_toml`.
fn node_files(dir: &Path, node_toml: &[u8]) -> Paths {
    let paths = Paths {
        defaults: dir.join("defaults.toml"),
        node: dir.join("node.toml"),
        passphrase: dir.join("mesh-passphrase"),
        profiles: dir.join("profiles.json"),
    };
    std::fs::write(&paths.defaults, DEFAULTS_TOML).expect("write");
    std::fs::write(&paths.profiles, PROFILES_JSON).expect("write");
    std::fs::write(&paths.node, node_toml).expect("write");
    paths
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// ADR-182 item 4: the same `node.toml` loads with the same revision, as after a restart of
    /// radiod, and one byte changed with another, so a client's `If-Match` is refused after any
    /// change of the file.
    #[test]
    fn a_revision_stands_while_the_file_does_and_changes_with_any_byte(
        bytes in proptest::collection::vec(any::<u8>(), 1..256),
        at in any::<proptest::sample::Index>(),
        flip in 1_u8..,
    ) {
        let tmp = tempfile::tempdir().expect("a directory");
        let paths = node_files(tmp.path(), &bytes);
        let first = load(&paths).revision();
        prop_assert!(first.is_some());
        prop_assert_eq!(load(&paths).revision(), first);
        let mut changed = bytes.clone();
        let byte = &mut changed[at.index(bytes.len())];
        *byte ^= flip;
        std::fs::write(&paths.node, &changed).expect("write");
        prop_assert_ne!(load(&paths).revision(), first);
    }
}

/// The settings never read the passphrase (ADR-076 item 3, ADR-190): a passphrase file that
/// cannot be read stops the configuration, as any unreadable file does, and leaves the settings
/// readable.
#[test]
fn a_passphrase_file_that_cannot_be_read_stops_the_configuration_and_not_the_settings() {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = tmp.path();
    std::fs::write(dir.join("defaults.toml"), DEFAULTS_TOML).expect("write");
    std::fs::write(dir.join("profiles.json"), PROFILES_JSON).expect("write");
    std::fs::write(dir.join("node.toml"), format!("{GROUND}{MESH}")).expect("write");
    // A directory where the passphrase file belongs: it exists, and does not read as a file.
    let paths = Paths {
        defaults: dir.join("defaults.toml"),
        node: dir.join("node.toml"),
        passphrase: dir.to_owned(),
        profiles: dir.join("profiles.json"),
    };
    let node = settings::load(&settings::Paths {
        defaults: paths.defaults.clone(),
        node: paths.node.clone(),
    })
    .expect("the settings read without the passphrase");
    assert_eq!(node.node_id().map(NodeId::get), Some(ID));
    let error = load(&paths)
        .into_assessment()
        .into_config()
        .map(|_| ())
        .expect_err("the passphrase cannot be read");
    assert_eq!(
        (error.kind(), error.to_string()),
        (
            ConfigErrorKind::Settings(SettingsErrorKind::Io),
            format!("cannot read {}", dir.display())
        )
    );
}

/// `load` reads the passphrase file no further than its bound (skein-passphrase, ADR-115): one
/// longer than any passphrase file keeps both bands down as not provisioned, as a short one does,
/// and is no read failure.
#[rstest]
#[case::valid(PASSPHRASE.to_vec(), (Ok(()), Ok(())))]
#[case::short(b"short".to_vec(), both_down(not_provisioned(&[MissingItem::Passphrase(
    PassphraseProblem::Invalid(PassphraseError::WrongLength(5)),
)])))]
#[case::a_mebibyte(vec![b'a'; 1 << 20], both_down(not_provisioned(&[MissingItem::Passphrase(
    PassphraseProblem::Invalid(PassphraseError::TooLong),
)])))]
fn load_reads_the_passphrase_file_up_to_its_bound(
    #[case] file: Vec<u8>,
    #[case] expected: (Outcome, Outcome),
) {
    let tmp = tempfile::tempdir().expect("a directory");
    let paths = node_files(tmp.path(), format!("{MESH}{GROUND}").as_bytes());
    std::fs::write(&paths.passphrase, file).expect("write");
    assert_eq!(outcomes(load(&paths).assessment()), expected);
}

/// Position of each variant in `VARIANTS`; the exhaustive match stops compiling when one is added.
fn mounting_index(m: Mounting) -> usize {
    match m {
        Mounting::Ground => 0,
        Mounting::Uas => 1,
    }
}

fn section_index(s: Section) -> usize {
    match s {
        Section::Cot => 0,
        Section::Ptt => 1,
        Section::Audio => 2,
        Section::Video => 3,
        Section::Qos => 4,
        Section::Gateway => 5,
        Section::Eud => 6,
    }
}

fn check_index(c: CheckId) -> usize {
    match c {
        CheckId::A1 => 0,
        CheckId::A4 => 1,
        CheckId::A6 => 2,
        CheckId::A14 => 3,
        CheckId::A16 => 4,
    }
}

fn radio_key_index(k: RadioKey) -> usize {
    match k {
        RadioKey::Enabled => 0,
        RadioKey::AntennaGainDbi => 1,
        RadioKey::FeedLossDb => 2,
    }
}

#[test]
fn mounting_section_check_and_key_names_round_trip() {
    for (i, &m) in Mounting::VARIANTS.iter().enumerate() {
        assert_eq!(mounting_index(m), i, "Mounting::VARIANTS order");
    }
    assert_text_forms::<Mounting>(&["ground", "uas"]);
    for (i, &s) in Section::VARIANTS.iter().enumerate() {
        assert_eq!(section_index(s), i, "Section::VARIANTS order");
    }
    assert_text_forms::<Section>(&["cot", "ptt", "audio", "video", "qos", "gateway", "eud"]);
    for (i, &c) in CheckId::VARIANTS.iter().enumerate() {
        assert_eq!(check_index(c), i, "CheckId::VARIANTS order");
    }
    assert_text_forms::<CheckId>(&["A1", "A4", "A6", "A14", "A16"]);
    for (i, &k) in RadioKey::VARIANTS.iter().enumerate() {
        assert_eq!(radio_key_index(k), i, "RadioKey::VARIANTS order");
    }
    assert_text_forms::<RadioKey>(&["enabled", "antenna_gain_dbi", "feed_loss_db"]);
    assert!("Ground".parse::<Mounting>().is_err());
    assert!("a6".parse::<CheckId>().is_err());
}

#[test]
fn down_reason_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<DownReasonKind>(&[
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

#[rstest]
#[case::unreadable(DownReasonKind::Unreadable, None)]
#[case::disabled_in_image(DownReasonKind::DisabledInImage, None)]
#[case::not_provisioned(DownReasonKind::NotProvisioned, None)]
#[case::callsign_required(DownReasonKind::CallsignRequired, Some(CheckId::A14))]
#[case::mounting_unset(DownReasonKind::MountingUnset, Some(CheckId::A1))]
#[case::mounting_forbids(DownReasonKind::MountingForbids, Some(CheckId::A4))]
#[case::antenna(DownReasonKind::Antenna, Some(CheckId::A6))]
#[case::tx_power_below_minimum(DownReasonKind::TxPowerBelowMinimum, Some(CheckId::A16))]
fn each_down_reason_kind_names_its_check_of_05_4(
    #[case] kind: DownReasonKind,
    #[case] check: Option<CheckId>,
) {
    assert_eq!(kind.check(), check);
}

#[test]
fn missing_item_kinds_print_as_their_names_in_order_and_parse_back() {
    assert_text_forms::<MissingItemKind>(&["node-id", "mesh-name", "passphrase"]);
    assert!(MissingItemKind::VARIANTS.is_sorted_by(|a, b| a < b));
    assert_eq!(
        MissingItemKind::from(&MissingItem::Passphrase(PassphraseProblem::NoFile)),
        MissingItemKind::Passphrase
    );
}

/// Every kind, the settings' nested ones included (owner decision of 2026-12-31 on #779): the
/// settings' in their order, then the configuration's own.
#[test]
fn config_error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<ConfigErrorKind>(&[
        "defaults-toml-invalid",
        "node-toml-invalid",
        "config-value-missing",
        "config-io",
        "profiles-json-invalid",
        "profile-not-shipped",
    ]);
}

#[test]
fn verdict_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<VerdictKind>(&[
        "run",
        "config-unreadable",
        "disabled-in-image",
        "not-provisioned",
        "callsign-required",
        "mounting-unset",
        "mounting-forbids-band",
        "antenna-data-invalid",
        "tx-power-below-minimum",
    ]);
    assert_eq!(
        "down".parse::<VerdictKind>().map_err(|e| e.to_string()),
        Err(r#"unknown verdict "down""#.to_owned())
    );
}

/// A configuration file that cannot be read is the settings' `config-io`, whichever file it is.
#[test]
fn an_unreadable_file_of_any_kind_is_the_settings_io_kind() {
    let io = |path: &str| ConfigError::Io {
        path: path.into(),
        source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
    };
    for error in [
        io("profiles.json"),
        io("mesh-passphrase"),
        ConfigError::Settings(SettingsError::Io {
            path: "node.toml".into(),
            source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        }),
    ] {
        assert_eq!(
            error.kind(),
            ConfigErrorKind::Settings(SettingsErrorKind::Io),
            "{error}"
        );
    }
}

#[test]
fn a_missing_value_is_named_by_its_key() {
    assert_eq!(Setting::Profile.to_string(), "node.profile");
    assert_eq!(
        Setting::Radio(Band::Mesh5, RadioKey::FeedLossDb).to_string(),
        "radio.mesh5.feed_loss_db"
    );
    for &band in Band::VARIANTS {
        for &key in RadioKey::VARIANTS {
            let mut table: Table = toml::from_str(DEFAULTS_TOML).expect("fixture is TOML");
            table["radio"][band.to_string().as_str()]
                .as_table_mut()
                .expect("band table")
                .remove(<&str>::from(key));
            let defaults = toml::to_string(&table).expect("serialisable");
            let error = assess_all(&defaults, None, None, PROFILES_JSON)
                .into_config()
                .expect_err("missing");
            assert!(
                matches!(error, ConfigError::Settings(SettingsError::Missing(Setting::Radio(b, k))) if b == band && k == key),
                "{band} {key}: {error:?}"
            );
        }
    }
}

#[rstest]
#[case::no_profile(DEFAULTS_TOML.replacen("profile = \"etsi\"\n", "", 1), "node.profile")]
#[case::no_band_switch(
    DEFAULTS_TOML.replacen("enabled = true\n", "", 1),
    "radio.mesh24.enabled"
)]
fn the_error_of_a_missing_value_names_its_key(#[case] defaults: String, #[case] key: &str) {
    let a = assess_all(&defaults, None, None, PROFILES_JSON);
    let error = a.config().map(|_| ()).expect_err("missing");
    assert_eq!(
        error.to_string(),
        format!("{key} is missing from both defaults.toml and node.toml")
    );
}

/// Lines a `node.toml` of the property tests is made of: valid, invalid and unreadable ones.
const NODE_TOML_LINES: &[&str] = &[
    "[mesh]\nname = \"alpha\"\n",
    "[mesh]\nname = \"\"\n",
    "[node]\nmounting = \"ground\"\n",
    "[node]\nmounting = \"uas\"\n",
    "[node]\nmounting = \"air\"\n",
    "[node]\nid = 7\n",
    "[node]\nid = 7\nmounting = \"ground\"\n",
    "[node]\nid = 300\n",
    "[node]\nprofile = \"fcc\"\n",
    "[radio.mesh24]\nantenna_gain_dbi = -2.0\n",
    "[radio.mesh24]\nantenna_gain_dbi = 9.0\n",
    "[radio.mesh5]\nfeed_loss_db = -1.0\n",
    "[radio.mesh5]\nfeed_loss_db = 7.0\n",
    "[radio.mesh5]\nenabled = false\n",
    "[radio.mesh5]\ntx_power_dbm = 40\n",
    "[radio.mesh5]\ntx_power_dbm = -3\n",
    "[radio.mesh24]\nantenna_gain_dbi = 25.0\n",
    "[radio.mesh5]\nantenna_gain_dbi = 27.01\nfeed_loss_db = 0.0\n",
    "[cot]\nformat = \"xml\"\n",
    "[bogus]\nx = 1\n",
    "garbage ===\n",
    "",
];

proptest! {
    /// Whatever node.toml and the passphrase file contain, a running band never breaks the
    /// provisioning rule, the mounting rules (A1, A4) or A6, and an unreadable node.toml runs nothing.
    #[test]
    fn no_band_runs_from_invalid_input(
        lines in prop::collection::vec(prop::sample::select(NODE_TOML_LINES), 0..6),
        passphrase in prop::sample::select(vec![
            None, Some(b"correct horse battery".to_vec()), Some(b"correct horse battery\n".to_vec()),
            Some(b"short".to_vec()), Some(b"tab\tinside phrase".to_vec()), Some(vec![b'p'; 64]),
        ]),
    ) {
        let node = lines.concat();
        let a = assess_node(Some(&node), passphrase.as_deref());
        if NodeToml::parse(node.clone()).is_err() {
            prop_assert!(matches!(outcomes(&a), (Err(DownReason::Unreadable), Err(DownReason::Unreadable))));
        }
        let config = a.config().ok();
        let plans = [
            match a.mesh24() { BandVerdict::Run(p) => Some((Band::Mesh24, p.node_id(), p.mesh().clone(), p.settings(), *p.tx_ceiling(), p.rules().limits().max_eirp())), BandVerdict::Down(_) => None },
            match a.mesh5() { BandVerdict::Run(p) => Some((Band::Mesh5, p.node_id(), p.mesh().clone(), p.settings(), *p.tx_ceiling(), p.rules().limits().max_eirp())), BandVerdict::Down(_) => None },
        ];
        for (band, node_id, mesh, settings, ceiling, eirp_limit) in plans.into_iter().flatten() {
            let config = config.expect("a running band implies a readable configuration");
            prop_assert_eq!(config.node_id(), Some(node_id), "{}: node ID", band);
            prop_assert!(settings.antenna_gain() >= Dbi::ZERO, "{band}: A6 gain");
            prop_assert!(settings.feed_loss() >= Db::ZERO, "{band}: A6 loss");
            // A16: the ceiling is settable, and with any card the EIRP stays within the limit.
            prop_assert!(ceiling.bound().is_none_or(|t| t.power() >= Dbm::ZERO), "{band}: A16");
            let power = ceiling.with_card_max(TxLevel::from_dbm(40));
            prop_assert!(eirp_limit.is_none_or(|limit| power.eirp_estimate() <= limit), "{band}: EIRP");
            let secret = mesh.passphrase().expose_secret();
            prop_assert!((8..=63).contains(&secret.len()) && secret.bytes().all(|b| (0x20..=0x7e).contains(&b)));
            prop_assert!(config.mesh_name().is_some());
            if band == Band::Mesh5 {
                // A1 and A4: mesh5 needs mounting = ground (etsi allows mesh24 for every mounting).
                prop_assert_eq!(config.mounting(), Some(Mounting::Ground));
            }
        }
    }

    /// Whatever node.toml contains, a preview shows what `assess` shows with a valid passphrase.
    #[test]
    fn a_preview_is_what_assess_gives_with_a_valid_passphrase(
        lines in prop::collection::vec(prop::sample::select(NODE_TOML_LINES), 0..6),
    ) {
        let node = lines.concat();
        prop_assert_eq!(
            shown(&preview_node(Some(&node))),
            shown(&assess_node(Some(&node), Some(PASSPHRASE)))
        );
    }

    /// Any text as node.toml: no panic, and either it parses or both bands are down.
    #[test]
    fn arbitrary_text_never_panics(text in ".{0,200}") {
        let a = assess_node(Some(&text), Some(PASSPHRASE));
        if a.config().is_err() {
            prop_assert!(matches!(outcomes(&a), (Err(DownReason::Unreadable), Err(DownReason::Unreadable))));
        }
    }
}
