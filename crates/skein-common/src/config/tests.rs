// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the node configuration on the real `defaults.toml` and `profiles.json` written by Nix
//! (fixtures kept equal to the Nix output by `checks.rust-fixtures`).

use proptest::prelude::*;
use serde_json::Value as Json;
use strum::VariantArray;
use toml::Table;

use super::*;
use crate::chan_seq::PairSequence;
use crate::fixtures::{DEFAULTS_TOML, PROFILES_JSON, RADIO_CASES_JSON};
use crate::identity::MacAddress;
use crate::name::assert_text_forms;
use crate::non_empty::NonEmpty;
use crate::regulatory::{
    Khz, LinkSecurity, LinkSettings, Mesh5Band, Mesh24Band, Mounting, Regdomain,
};
use crate::tx_power::{
    self, Antenna, AntennaFault, Limit, MaxEirp, PowerLimits, TxCeiling, TxLevel,
};
use crate::units::{Db, Dbi, Dbm};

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

/// A verdict-table row: case, `node.toml`, passphrase file, expected (`mesh24`, `mesh5`).
type Row<'a> = (
    &'a str,
    Option<String>,
    Option<&'a [u8]>,
    (Outcome, Outcome),
);

fn outcome<P>(verdict: &BandVerdict<P>) -> Outcome {
    match verdict {
        BandVerdict::Run(_) => Ok(()),
        BandVerdict::Down(reason) => Err(reason.clone()),
    }
}

/// The reason of a node that lacks `items`.
fn not_provisioned(items: &[MissingItem]) -> DownReason {
    DownReason::NotProvisioned(NonEmpty::try_from_vec(items.to_vec()).expect("at least one item"))
}

/// The A16 reason of a band with these limits, gain (dBi), no feed loss and this request (dBm).
fn below_minimum(limits: PowerLimits, gain: i16, request: Option<i16>) -> DownReason {
    DownReason::TxPowerBelowMinimum(
        tx_power::ceiling(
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
    config: Result<Settings, &'static str>,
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
    rules: BandRules,
}

#[derive(Debug, PartialEq)]
enum BandRules {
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
                    .map(|&section| config.section(section).cloned())
                    .collect(),
            })
            .map_err(ConfigError::kind),
        mesh24: verdict(
            a.mesh24()
                .map(|plan| plain(plan.band_plan(), BandRules::Mesh24(plan.rules().clone()))),
        ),
        mesh5: verdict(a.mesh5().map(|plan| {
            let rules = BandRules::Mesh5 {
                rules: plan.rules().clone(),
                ground: plan.ground(),
                pairs: plan.pair_sequence(),
            };
            plain(plan.band_plan(), rules)
        })),
    }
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

/// Every verdict row of the plan (05 §5.4, ADR-076, ADR-079), on the fixtures.
#[expect(clippy::too_many_lines, reason = "one table with a row per verdict")]
fn verdict_rows() -> [Row<'static>; 19] {
    use AntennaFault::{NegativeFeedLoss, NegativeGain, NegativeGainAndFeedLoss};
    use DownReason::{Antenna, MountingForbids, MountingUnset};
    use MissingItem::{MeshName, NodeId as Id, Passphrase};
    use PassphraseProblem::{Invalid, NoFile};
    let both = |reason: DownReason| (Err(reason.clone()), Err(reason));
    // etsi limits (05 §3.2): mesh24 20 dBm EIRP, mesh5 27 dBm EIRP.
    let (mesh24, mesh5) = (
        PowerLimits::new(Some(MaxEirp(Dbm::from_whole(20))), None),
        PowerLimits::new(Some(MaxEirp(Dbm::from_whole(27))), None),
    );
    [
        (
            "fresh node",
            None,
            None,
            both(not_provisioned(&[Id, MeshName, Passphrase(NoFile)])),
        ),
        (
            "mesh name only",
            Some(MESH.into()),
            None,
            both(not_provisioned(&[Id, Passphrase(NoFile)])),
        ),
        (
            "passphrase only",
            None,
            Some(PASSPHRASE),
            both(not_provisioned(&[Id, MeshName])),
        ),
        (
            "node ID only",
            Some(NODE.into()),
            None,
            both(not_provisioned(&[MeshName, Passphrase(NoFile)])),
        ),
        (
            "mesh name and passphrase without node ID",
            Some(format!("{MESH}[node]\nmounting = \"ground\"\n")),
            Some(PASSPHRASE),
            both(not_provisioned(&[Id])),
        ),
        (
            "node ID and passphrase without mesh name",
            Some(GROUND.into()),
            Some(PASSPHRASE),
            both(not_provisioned(&[MeshName])),
        ),
        (
            "short passphrase",
            Some(format!("{MESH}{GROUND}")),
            Some(b"short"),
            both(not_provisioned(&[Passphrase(Invalid(
                PassphraseError::WrongLength(5),
            ))])),
        ),
        (
            "provisioned, mounting unset",
            Some(format!("{MESH}{NODE}")),
            Some(PASSPHRASE),
            (Ok(()), Err(MountingUnset)),
        ),
        (
            "ground",
            Some(format!("{MESH}{GROUND}")),
            Some(PASSPHRASE),
            (Ok(()), Ok(())),
        ),
        (
            "uas",
            Some(format!("{MESH}[node]\nid = 7\nmounting = \"uas\"\n")),
            Some(PASSPHRASE),
            (Ok(()), Err(MountingForbids(Mounting::Uas))),
        ),
        (
            "negative mesh24 gain",
            Some(format!(
                "{MESH}{GROUND}[radio.mesh24]\nantenna_gain_dbi = -1.0\n"
            )),
            Some(PASSPHRASE),
            (Err(Antenna(NegativeGain)), Ok(())),
        ),
        (
            "negative mesh5 feed loss",
            Some(format!(
                "{MESH}{GROUND}[radio.mesh5]\nfeed_loss_db = -0.5\n"
            )),
            Some(PASSPHRASE),
            (Ok(()), Err(Antenna(NegativeFeedLoss))),
        ),
        (
            "both negative on mesh24",
            Some(format!(
                "{MESH}{GROUND}[radio.mesh24]\nantenna_gain_dbi = -1.0\nfeed_loss_db = -1.0\n"
            )),
            Some(PASSPHRASE),
            (Err(Antenna(NegativeGainAndFeedLoss)), Ok(())),
        ),
        (
            "feed loss above 3 dB is clamped later, not rejected",
            Some(format!(
                "{MESH}{GROUND}[radio.mesh24]\nfeed_loss_db = 4.5\n"
            )),
            Some(PASSPHRASE),
            (Ok(()), Ok(())),
        ),
        (
            "provisioning comes before antenna data",
            Some(format!("{GROUND}[radio.mesh24]\nantenna_gain_dbi = -1.0\n")),
            Some(PASSPHRASE),
            both(not_provisioned(&[MeshName])),
        ),
        (
            "mounting comes before antenna data",
            Some(format!(
                "{MESH}{NODE}[radio.mesh5]\nantenna_gain_dbi = -1.0\n"
            )),
            Some(PASSPHRASE),
            (Ok(()), Err(MountingUnset)),
        ),
        (
            "antenna gain above the mesh24 EIRP limit: 20 − 21 < 0 dBm (A16)",
            Some(format!(
                "{MESH}{GROUND}[radio.mesh24]\nantenna_gain_dbi = 21.0\n"
            )),
            Some(PASSPHRASE),
            (Err(below_minimum(mesh24, 21, None)), Ok(())),
        ),
        (
            "negative mesh5 request (A16)",
            Some(format!("{MESH}{GROUND}[radio.mesh5]\ntx_power_dbm = -1\n")),
            Some(PASSPHRASE),
            (Ok(()), Err(below_minimum(mesh5, 5, Some(-1)))),
        ),
        (
            "A6 comes before A16",
            Some(format!(
                "{MESH}{GROUND}[radio.mesh24]\nantenna_gain_dbi = 25.0\nfeed_loss_db = -1.0\n"
            )),
            Some(PASSPHRASE),
            (Err(Antenna(NegativeFeedLoss)), Ok(())),
        ),
    ]
}

#[test]
fn every_verdict_row_of_the_plan() {
    for (what, node, passphrase, expected) in verdict_rows() {
        let a = assess_node(node.as_deref(), passphrase);
        assert_eq!(outcomes(&a), expected, "{what}");
    }
}

#[test]
fn a_preview_gives_every_verdict_row_what_assess_gives_with_a_valid_passphrase() {
    for (what, node, passphrase, expected) in verdict_rows() {
        let node = node.as_deref();
        let previewed = preview_node(node);
        assert_eq!(
            shown(&previewed),
            shown(&assess_node(node, Some(PASSPHRASE))),
            "{what}"
        );
        if passphrase == Some(PASSPHRASE) {
            assert_eq!(
                outcomes(&previewed),
                expected,
                "{what}: the row's own verdict"
            );
        }
    }
}

#[test]
fn a_preview_assumes_the_passphrase_and_nothing_else() {
    use MissingItem::{MeshName, NodeId as Id};
    for (what, node, missing) in [
        ("fresh node", None, vec![Id, MeshName]),
        ("mesh name only", Some(MESH.to_owned()), vec![Id]),
        ("node ID only", Some(GROUND.to_owned()), vec![MeshName]),
        (
            "node ID and mesh name",
            Some(format!("{MESH}{GROUND}")),
            vec![],
        ),
    ] {
        let expected = NonEmpty::try_from_vec(missing)
            .map_or(Ok(()), |items| Err(DownReason::NotProvisioned(items)));
        assert_eq!(
            outcomes(&preview_node(node.as_deref())),
            (expected.clone(), expected),
            "{what}"
        );
    }
}

#[test]
fn a_node_without_a_passphrase_is_not_provisioned_but_its_preview_runs() {
    let node = format!("{MESH}{GROUND}");
    for (what, passphrase, problem) in [
        ("no file", None, PassphraseProblem::NoFile),
        (
            "short passphrase",
            Some(b"short".as_slice()),
            PassphraseProblem::Invalid(PassphraseError::WrongLength(5)),
        ),
    ] {
        let missing = not_provisioned(&[MissingItem::Passphrase(problem)]);
        assert_eq!(
            outcomes(&assess_node(Some(&node), passphrase)),
            (Err(missing.clone()), Err(missing)),
            "{what}"
        );
    }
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

#[test]
fn a_preview_reads_the_image_and_the_profiles_as_assess_does() {
    let mut callsign: Json = serde_json::from_str(PROFILES_JSON).expect("fixture is JSON");
    callsign["etsi"]["callsignId"] = Json::Bool(true);
    let callsign = callsign.to_string();
    let mut uas_mesh5: Json = serde_json::from_str(PROFILES_JSON).expect("fixture is JSON");
    uas_mesh5["etsi"]["mountings"]["uas"]["mesh5"] = Json::Bool(true);
    let uas_mesh5 = uas_mesh5.to_string();
    let disabled = defaults_with("mesh5", "enabled", false.into());
    let named = format!("{DEFAULTS_TOML}\n[mesh]\nname = \"alpha\"\n");
    let ground = format!("{MESH}{GROUND}");
    let uas = format!("{MESH}[node]\nid = 7\nmounting = \"uas\"\n");
    let image_id = DEFAULTS_TOML.replacen("[node]\n", "[node]\nid = 3\n", 1);
    for (what, defaults, node, profiles) in [
        (
            "mesh5 disabled in the image",
            &*disabled,
            Some(&*ground),
            PROFILES_JSON,
        ),
        (
            "a fresh node, mesh5 disabled",
            &disabled,
            None,
            PROFILES_JSON,
        ),
        (
            "a callsign required",
            DEFAULTS_TOML,
            Some(&ground),
            &callsign,
        ),
        (
            "a callsign given",
            DEFAULTS_TOML,
            Some(&format!("{ground}callsign = \"IU0XYZ\"\n")),
            &callsign,
        ),
        (
            "uas, whatever the table says",
            DEFAULTS_TOML,
            Some(&uas),
            &uas_mesh5,
        ),
        (
            "the node ID from the image",
            &image_id,
            Some(MESH),
            PROFILES_JSON,
        ),
        (
            "node.toml unreadable",
            DEFAULTS_TOML,
            Some("[node\n"),
            PROFILES_JSON,
        ),
        (
            "profile not shipped",
            DEFAULTS_TOML,
            Some("[node]\nprofile = \"fcc\"\n"),
            PROFILES_JSON,
        ),
        ("mesh name in the image", &named, None, PROFILES_JSON),
        ("broken profiles", DEFAULTS_TOML, None, "{}"),
    ] {
        assert_eq!(
            shown(&preview_all(defaults, node, profiles)),
            shown(&assess_all(defaults, node, Some(PASSPHRASE), profiles)),
            "{what}"
        );
    }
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
        ("tx-power-below-minimum", Some(CheckId::A16))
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
    let mut profiles: Json = serde_json::from_str(PROFILES_JSON).expect("fixture is JSON");
    profiles["etsi"]["callsignId"] = Json::Bool(true);
    let profiles = profiles.to_string();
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

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one table with a row per way to be unreadable"
)]
fn an_unreadable_configuration_keeps_both_bands_down() {
    let node = |text: &str| assess_node(Some(text), Some(PASSPHRASE));
    let cases = [
        ("syntax error", node("[node\n"), "node-toml-invalid"),
        (
            "unknown section",
            node("[radios]\nx = 1\n"),
            "node-toml-invalid",
        ),
        (
            "unknown key",
            node("[node]\nmountng = \"ground\"\n"),
            "node-toml-invalid",
        ),
        (
            "image-only key",
            node("[radio.mesh5]\nenabled = true\n"),
            "node-toml-invalid",
        ),
        (
            "unknown mounting",
            node("[node]\nmounting = \"air\"\n"),
            "node-toml-invalid",
        ),
        ("node ID 0", node("[node]\nid = 0\n"), "node-toml-invalid"),
        (
            "node ID 255",
            node("[node]\nid = 255\n"),
            "node-toml-invalid",
        ),
        (
            "callsign too long",
            node(&format!("[node]\ncallsign = \"{}\"\n", "x".repeat(33))),
            "node-toml-invalid",
        ),
        (
            "callsign with a tab",
            node("[node]\ncallsign = \"a\\tb\"\n"),
            "node-toml-invalid",
        ),
        (
            "mesh name too long",
            node(&format!("[mesh]\nname = \"{}\"\n", "m".repeat(27))),
            "node-toml-invalid",
        ),
        (
            "gain not a number",
            node("[radio.mesh24]\nantenna_gain_dbi = nan\n"),
            "node-toml-invalid",
        ),
        (
            "gain as text",
            node("[radio.mesh24]\nantenna_gain_dbi = \"5\"\n"),
            "node-toml-invalid",
        ),
        (
            "unknown profile",
            node("[node]\nprofile = \"nope\"\n"),
            "node-toml-invalid",
        ),
        (
            "profile not shipped",
            node("[node]\nprofile = \"fcc\"\n"),
            "profile-not-shipped",
        ),
        (
            "mesh name in the image",
            assess_all(
                &format!("{DEFAULTS_TOML}\n[mesh]\nname = \"alpha\"\n"),
                None,
                None,
                PROFILES_JSON,
            ),
            "defaults-toml-invalid",
        ),
        (
            "empty mesh section in the image",
            assess_all(
                &format!("{DEFAULTS_TOML}\n[mesh]\n"),
                None,
                None,
                PROFILES_JSON,
            ),
            "defaults-toml-invalid",
        ),
        (
            "mesh as a number in the image",
            assess_all(
                &format!("mesh = 1\n{DEFAULTS_TOML}"),
                None,
                None,
                PROFILES_JSON,
            ),
            "defaults-toml-invalid",
        ),
        (
            "mesh as an empty array in the image",
            assess_all(
                &format!("mesh = []\n{DEFAULTS_TOML}"),
                None,
                None,
                PROFILES_JSON,
            ),
            "defaults-toml-invalid",
        ),
        (
            "image without band switch",
            assess_all(
                &DEFAULTS_TOML.replacen("enabled = true\n", "", 1),
                None,
                None,
                PROFILES_JSON,
            ),
            "config-value-missing",
        ),
        (
            "broken profiles",
            assess_all(DEFAULTS_TOML, None, None, "{}"),
            "profiles-json-invalid",
        ),
    ];
    for (what, a, kind) in cases {
        assert_eq!(
            a.config().map(|_| ()).map_err(ConfigError::kind),
            Err(kind),
            "{what}"
        );
        assert_eq!(
            outcomes(&a),
            (Err(DownReason::Unreadable), Err(DownReason::Unreadable)),
            "{what}"
        );
    }
}

#[test]
fn node_toml_accepts_what_the_node_can_read_and_nothing_else() {
    // Each text and whether the node reads it: valid ones, then one per way to be unreadable.
    let cases = [
        ("empty file", String::new(), true),
        ("node ID", NODE.to_owned(), true),
        ("mounting", GROUND.to_owned(), true),
        ("mesh name", MESH.to_owned(), true),
        (
            "radio and service sections",
            "[radio.mesh24]\nantenna_gain_dbi = 5.0\n[gateway]\nuplink_enabled = true\n".to_owned(),
            true,
        ),
        ("syntax error", "[node\n".to_owned(), false),
        ("unknown section", "[radios]\nx = 1\n".to_owned(), false),
        (
            "unknown key",
            "[node]\nmountng = \"ground\"\n".to_owned(),
            false,
        ),
        (
            "image-only key",
            "[radio.mesh5]\nenabled = true\n".to_owned(),
            false,
        ),
        ("node ID 0", "[node]\nid = 0\n".to_owned(), false),
        (
            "mesh name too long",
            format!("[mesh]\nname = \"{}\"\n", "m".repeat(27)),
            false,
        ),
        (
            "gain not a number",
            "[radio.mesh24]\nantenna_gain_dbi = nan\n".to_owned(),
            false,
        ),
        (
            "unknown profile",
            "[node]\nprofile = \"nope\"\n".to_owned(),
            false,
        ),
    ];
    for (what, text, readable) in cases {
        let assessed = assess_node(Some(&text), Some(PASSPHRASE));
        let node_unreadable = matches!(assessed.config(), Err(ConfigError::Node(_)));
        assert_eq!(!node_unreadable, readable, "{what}: assess");
        match NodeToml::parse(text.clone()) {
            Ok(node_toml) => {
                assert!(readable, "{what}: NodeToml accepted an unreadable file");
                assert_eq!(node_toml.as_str(), text, "{what}");
            }
            Err(error) => {
                assert!(!readable, "{what}: NodeToml refused a readable file");
                assert_eq!(error.kind(), "node-toml-invalid", "{what}");
            }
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
        Err("profile-not-shipped")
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

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one table per file with a row per section written as an array"
)]
fn a_section_written_as_an_array_is_refused_at_the_array() {
    // Each case, the text, the array (where the error points) and the message. A section that is
    // a struct names itself; a service section is a raw table, refused with toml's own message.
    let in_node_toml = [
        (
            "node",
            "node = [7, \"IU0XYZ\", \"etsi\", \"ground\"]\n",
            "[7, \"IU0XYZ\", \"etsi\", \"ground\"]",
            "invalid type: sequence, expected the [node] table",
        ),
        (
            "array of node tables",
            "[[node]]\nid = 7\n",
            "[[node]]",
            "invalid type: sequence, expected the [node] table",
        ),
        (
            "mesh",
            "mesh = [\"alpha\"]\n",
            "[\"alpha\"]",
            "invalid type: sequence, expected the [mesh] table",
        ),
        (
            "radio",
            "radio = [{}, {}]\n",
            "[{}, {}]",
            "invalid type: sequence, expected the [radio] table",
        ),
        (
            "band",
            "radio.mesh24 = [3.0, 0.0, 17]\n",
            "[3.0, 0.0, 17]",
            "invalid type: sequence, expected the [radio.mesh24] table",
        ),
        (
            "band in an inline table",
            "radio = { mesh5 = [3.0, 0.0, 17] }\n",
            "[3.0, 0.0, 17]",
            "invalid type: sequence, expected the [radio.mesh5] table",
        ),
        (
            "array of band tables",
            "[[radio.mesh5]]\nantenna_gain_dbi = 3.0\n",
            "[[radio.mesh5]]",
            "invalid type: sequence, expected the [radio.mesh5] table",
        ),
        (
            "service section",
            "gateway = [true]\n",
            "[true]",
            "invalid type: sequence, expected a map",
        ),
        (
            "array of service tables",
            "[[eud]]\nnmea = true\n",
            "[[eud]]",
            "invalid type: sequence, expected a map",
        ),
    ];
    for (what, text, array, message) in in_node_toml {
        let parsed = NodeToml::parse(text.to_owned()).expect_err(what);
        let assessed = assess_node(Some(text), Some(PASSPHRASE));
        let Err(ConfigError::Node(read)) = assessed.config() else {
            panic!("{what}: {:?}", assessed.config().err());
        };
        for error in [&parsed, read] {
            assert_eq!(error.kind(), "node-toml-invalid", "{what}");
            assert_eq!(error.message(), message, "{what}");
            assert_eq!(error.span().map(|span| &text[span]), Some(array), "{what}");
        }
    }
    let in_defaults_toml = [
        (
            "node",
            "node = [7, \"IU0XYZ\", \"etsi\", \"ground\"]\n",
            "[7, \"IU0XYZ\", \"etsi\", \"ground\"]",
            "invalid type: sequence, expected the [node] table",
        ),
        (
            "radio",
            "radio = [{}, {}]\n",
            "[{}, {}]",
            "invalid type: sequence, expected the [radio] table",
        ),
        (
            "band",
            "radio.mesh24 = [true, 5.0, 0.0, 17]\n",
            "[true, 5.0, 0.0, 17]",
            "invalid type: sequence, expected the [radio.mesh24] table",
        ),
        (
            "mesh, which the image never has",
            "mesh = []\n",
            "[]",
            "invalid type: sequence, expected unit",
        ),
        (
            "service section",
            "cot = [\"protobuf\"]\n",
            "[\"protobuf\"]",
            "invalid type: sequence, expected a map",
        ),
    ];
    for (what, text, array, message) in in_defaults_toml {
        let assessed = assess_all(text, None, None, PROFILES_JSON);
        let Err(error @ ConfigError::Defaults(cause)) = assessed.config() else {
            panic!("{what}: {:?}", assessed.config().err());
        };
        assert_eq!(error.kind(), "defaults-toml-invalid", "{what}");
        assert_eq!(cause.message(), message, "{what}");
        assert_eq!(cause.span().map(|span| &text[span]), Some(array), "{what}");
    }
}

#[test]
fn a_section_of_any_other_form_keeps_serdes_error() {
    // Each case, the text, where the error points and the message: only an array is refused by
    // the section, every other error is the derived reading's own.
    let cases = [
        (
            "band as a number",
            "radio.mesh24 = 1\n",
            "1",
            "invalid type: integer `1`, expected struct BandSection",
        ),
        (
            "mesh as text",
            "mesh = \"alpha\"\n",
            "\"alpha\"",
            "invalid type: string \"alpha\", expected struct MeshSection",
        ),
        (
            "unknown key of an inline band",
            "radio = { mesh5 = { enabled = true } }\n",
            "enabled",
            "unknown field `enabled`, expected one of `antenna_gain_dbi`, `feed_loss_db`, \
             `tx_power_dbm`",
        ),
        (
            "value out of range in an inline node",
            "node = { id = 300 }\n",
            "300",
            "node ID must be 1–254, got 300",
        ),
    ];
    for (what, text, at, message) in cases {
        let error = NodeToml::parse(text.to_owned()).expect_err(what);
        assert_eq!(error.message(), message, "{what}");
        assert_eq!(error.span().map(|span| &text[span]), Some(at), "{what}");
    }
}

#[test]
fn a_section_that_is_not_a_struct_reads_as_toml_reads_it() {
    // No section is an `Option`; one read through `table` would still read as toml reads it.
    #[derive(Debug, PartialEq, serde::Deserialize)]
    struct File {
        #[serde(default, deserialize_with = "table::node")]
        node: Option<Table>,
    }
    let file: File = toml::from_str("[node]\nid = 7\n").expect("an optional table");
    let node: Table = "id = 7\n".parse().expect("TOML");
    assert_eq!(file, File { node: Some(node) });
}

#[test]
fn the_nodes_own_reading_of_node_toml_fails_with_the_same_error() {
    let text = "[node]\nid = 7\nmountng = \"ground\"\n";
    let assessed = assess_node(Some(text), Some(PASSPHRASE));
    let Err(ConfigError::Node(error)) = assessed.config() else {
        panic!("node.toml is unreadable: {:?}", assessed.config().err());
    };
    let span = error.span().expect("the parser knows where");
    assert_eq!(&text[span], "mountng");
    let config_error = assessed.config().expect_err("unreadable");
    assert_eq!(config_error.kind(), "node-toml-invalid");
    // The node.toml error's own text, once, then its cause.
    assert_eq!(config_error.to_string(), "node.toml is not valid");
    let cause = std::error::Error::source(config_error).expect("the parser's error");
    assert!(cause.to_string().contains("mountng"), "{cause}");
}

#[test]
fn the_inputs_debug_output_hides_the_passphrase_and_shows_the_rest() {
    let secret = "zebra quartz plinth";
    let content = format!("{secret}\n");
    let provisioned = Inputs {
        defaults_toml: "defaults text",
        node_toml: Some("node text"),
        passphrase: Some(content.as_bytes()),
        profiles_json: "profiles text",
    };
    let fresh = Inputs {
        passphrase: None,
        ..provisioned
    };
    // A derived `Debug` shows a byte slice as decimals, one per line with `{:#?}`: compared
    // without whitespace, both forms show this list.
    let squeeze = |text: &str| text.split_whitespace().collect::<String>();
    let decimals = squeeze(&format!("{:?}", secret.as_bytes()));
    let decimals = decimals.trim_start_matches('[').trim_end_matches(']');
    for (what, shown, passphrase) in [
        (
            "{:?}",
            format!("{provisioned:?}"),
            "passphrase:Some(<redacted>)",
        ),
        (
            "{:#?}",
            format!("{provisioned:#?}"),
            "passphrase:Some(<redacted>,)",
        ),
        ("{:?} fresh", format!("{fresh:?}"), "passphrase:None"),
    ] {
        assert!(!shown.contains(secret), "{what}: {shown}");
        assert!(!squeeze(&shown).contains(decimals), "{what}: {shown}");
        assert!(squeeze(&shown).contains(passphrase), "{what}: {shown}");
        for field in ["\"defaults text\"", "\"node text\"", "\"profiles text\""] {
            assert!(shown.contains(field), "{what}: {field} in {shown}");
        }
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

#[test]
fn a_band_plans_mac_is_its_mesh_interfaces_of_04_section_9() {
    let a = provisioned(GROUND);
    for (band, mac) in [
        (Band::Mesh24, "02:73:00:07:00:24"),
        (Band::Mesh5, "02:73:00:07:00:05"),
    ] {
        let BandVerdict::Run(plan) = a.band(band) else {
            panic!("{band} runs")
        };
        assert_eq!(plan.mac().to_string(), mac, "{band}");
    }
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
    let mut profiles: Json = serde_json::from_str(PROFILES_JSON).expect("fixture is JSON");
    profiles["etsi"]["mountings"]["uas"]["mesh5"] = Json::Bool(true);
    let profiles = profiles.to_string();
    let uas = format!("{MESH}[node]\nid = 7\nmounting = \"uas\"\n");
    let a = assess_all(DEFAULTS_TOML, Some(&uas), Some(PASSPHRASE), &profiles);
    assert_eq!(
        outcomes(&a),
        (Ok(()), Err(DownReason::MountingForbids(Mounting::Uas)))
    );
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

#[test]
fn the_node_id_comes_from_node_toml_else_the_image() {
    let image = |id: u8| DEFAULTS_TOML.replacen("[node]\n", &format!("[node]\nid = {id}\n"), 1);
    for (what, defaults, node, expected) in [
        ("image only", image(3), MESH.to_owned(), Some(3)),
        (
            "node.toml wins",
            image(3),
            format!("{MESH}{NODE}"),
            Some(ID),
        ),
        (
            "node.toml only",
            DEFAULTS_TOML.to_owned(),
            format!("{MESH}{NODE}"),
            Some(ID),
        ),
        ("neither", DEFAULTS_TOML.to_owned(), MESH.to_owned(), None),
    ] {
        let a = assess_all(&defaults, Some(&node), Some(PASSPHRASE), PROFILES_JSON);
        let config = a.config().expect("readable");
        assert_eq!(config.node_id().map(NodeId::get), expected, "{what}");
        let mesh24 = match a.mesh24() {
            BandVerdict::Run(plan) => Ok(plan.node_id().get()),
            BandVerdict::Down(reason) => Err(reason),
        };
        let expected = expected.ok_or_else(|| not_provisioned(&[MissingItem::NodeId]));
        assert_eq!(mesh24, expected, "{what}");
    }
}

#[test]
fn service_sections_merge_deeply_and_overrides_win() {
    let defaults = format!("{DEFAULTS_TOML}\n[gateway.nested]\nkeep = 1\nchange = 1\n");
    let node = format!(
        "{MESH}[cot]\nformat = \"xml\"\n[gateway]\nhealth_targets = [\"10.0.0.1\"]\n[gateway.nested]\nchange = 2\n"
    );
    let a = assess_all(&defaults, Some(&node), Some(PASSPHRASE), PROFILES_JSON);
    let config = a.config().expect("readable");
    let cot = config.section(Section::Cot).expect("cot");
    assert_eq!(cot["format"].as_str(), Some("xml"));
    let gateway = config.section(Section::Gateway).expect("gateway");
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
    assert!(config.section(Section::Ptt).is_none(), "in neither file");
}

#[test]
fn tables_merge_key_by_key_and_every_other_value_is_replaced_whole() {
    for (what, base, overrides, expected) in [
        ("nothing over nothing", "", "", ""),
        ("a key kept", "a = 1\n", "", "a = 1\n"),
        ("a key added", "a = 1\n", "b = 2\n", "a = 1\nb = 2\n"),
        ("a value replaced", "a = 1\n", "a = 2\n", "a = 2\n"),
        (
            "an array replaced",
            "a = [1, 2]\n",
            "a = [3]\n",
            "a = [3]\n",
        ),
        (
            "nested tables merged",
            "t.keep = 1\nt.change = 1\nt.u.deep = 1\n",
            "t.change = 2\nt.u.new = 2\n",
            "t.keep = 1\nt.change = 2\nt.u.deep = 1\nt.u.new = 2\n",
        ),
        ("a table over a value", "t = 1\n", "t.a = 2\n", "t.a = 2\n"),
        ("a value over a table", "t.a = 1\n", "t = 2\n", "t = 2\n"),
    ] {
        let table = |text: &str| text.parse::<Table>().expect("test TOML");
        assert_eq!(
            merge_tables(table(base), table(overrides)),
            table(expected),
            "{what}"
        );
    }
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
        outcome(&fresh.mesh24()),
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
        broken.config().map(|_| ()).map_err(ConfigError::kind),
        Err("config-io")
    );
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
fn a_missing_value_is_named_by_its_key() {
    assert_eq!(Setting::Profile.to_string(), "node.profile");
    assert_eq!(
        Setting::Radio(Band::Mesh5, RadioKey::FeedLossDb).to_string(),
        "radio.mesh5.feed_loss_db"
    );
    for (what, defaults, key) in [
        (
            "no profile",
            DEFAULTS_TOML.replacen("profile = \"etsi\"\n", "", 1),
            "node.profile",
        ),
        (
            "no band switch",
            DEFAULTS_TOML.replacen("enabled = true\n", "", 1),
            "radio.mesh24.enabled",
        ),
    ] {
        let a = assess_all(&defaults, None, None, PROFILES_JSON);
        let error = a.config().map(|_| ()).expect_err(what);
        assert_eq!(
            error.to_string(),
            format!("{key} is missing from both defaults.toml and node.toml"),
            "{what}"
        );
    }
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
                matches!(error, ConfigError::Missing(Setting::Radio(b, k)) if b == band && k == key),
                "{band} {key}: {error:?}"
            );
        }
    }
}

/// TOML for an optional value: the key line or nothing.
fn line(key: &str, value: Option<String>) -> String {
    value.map_or_default(|v| format!("{key} = {v}\n"))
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
    /// A value in node.toml wins over the default; a missing one keeps the default.
    #[test]
    fn merge_takes_the_override_else_the_default(
        d_id in proptest::option::of(1u8..=254), o_id in proptest::option::of(1u8..=254),
        d_mount in proptest::option::of(prop::sample::select(Mounting::VARIANTS)),
        o_mount in proptest::option::of(prop::sample::select(Mounting::VARIANTS)),
        o_gain in proptest::option::of(-5.0f64..20.0), o_loss in proptest::option::of(-1.0f64..6.0),
        d_tx in proptest::option::of(0.0f64..30.0), o_tx in proptest::option::of(0.0f64..30.0),
    ) {
        let defaults = format!(
            "[node]\nprofile = \"etsi\"\n{}{}[radio.mesh24]\nenabled = true\nantenna_gain_dbi = 5.0\nfeed_loss_db = 0.0\n{}[radio.mesh5]\nenabled = true\nantenna_gain_dbi = 5.0\nfeed_loss_db = 0.0\n",
            line("id", d_id.map(|v| v.to_string())),
            line("mounting", d_mount.map(|m| format!("\"{m}\""))),
            line("tx_power_dbm", d_tx.map(|v| format!("{v:?}"))),
        );
        let node = format!(
            "[node]\n{}{}[radio.mesh24]\n{}{}{}",
            line("id", o_id.map(|v| v.to_string())),
            line("mounting", o_mount.map(|m| format!("\"{m}\""))),
            line("antenna_gain_dbi", o_gain.map(|v| format!("{v:?}"))),
            line("feed_loss_db", o_loss.map(|v| format!("{v:?}"))),
            line("tx_power_dbm", o_tx.map(|v| format!("{v:?}"))),
        );
        let merged = Merged::new(
            DefaultsFile::parse(&defaults).expect("defaults parse"),
            NodeFile::parse(&node).expect("node parses"),
        );
        prop_assert_eq!(merged.node.id.map(NodeId::get), o_id.or(d_id));
        prop_assert_eq!(merged.node.mounting, o_mount.or(d_mount));
        let band = merged.radio.get(Band::Mesh24);
        let finite = |v: f64| Dbm::try_from(v).expect("finite");
        prop_assert_eq!(band.antenna_gain_dbi, Some(o_gain.map_or(Dbi::from_whole(5), |v| Dbi::try_from(v).expect("finite"))));
        prop_assert_eq!(band.feed_loss_db, Some(o_loss.map_or(Db::ZERO, |v| Db::try_from(v).expect("finite"))));
        prop_assert_eq!(band.tx_power_dbm, o_tx.or(d_tx).map(finite));
        prop_assert_eq!(merged.radio.get(Band::Mesh5).antenna_gain_dbi, Some(Dbi::from_whole(5)));
    }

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
        if NodeFile::parse(&node).is_err() {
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
