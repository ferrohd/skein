// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the node configuration on the real `defaults.toml` and `profiles.json` written by Nix
//! (fixtures kept equal to the Nix output by `checks.rust-fixtures`).

use proptest::prelude::*;
use serde_json::Value as Json;
use toml::Table;

use super::*;
use crate::regulatory::Mounting;

const DEFAULTS: &str = include_str!("../../tests/fixtures/defaults.toml");
const PROFILES: &str = include_str!("../../tests/fixtures/profiles.json");
const A6_CASES: &str = include_str!("../../tests/fixtures/a6-cases.json");
const PASSPHRASE: &[u8] = b"correct horse battery\n";
const MESH: &str = "[mesh]\nname = \"alpha\"\n";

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
    assess_all(DEFAULTS, node, passphrase, PROFILES)
}

/// A provisioned node with `extra` appended to its `node.toml`.
fn provisioned(extra: &str) -> Assessment {
    assess_node(Some(&format!("{MESH}{extra}")), Some(PASSPHRASE))
}

/// A verdict without its plan, for table tests.
type Outcome = Result<(), DownReason>;

/// A verdict-table row: case, `node.toml`, passphrase file, expected `mesh24`, expected `mesh5`.
type Row<'a> = (&'a str, Option<String>, Option<&'a [u8]>, Outcome, Outcome);

fn outcome<P>(verdict: &BandVerdict<P>) -> Outcome {
    match verdict {
        BandVerdict::Run(_) => Ok(()),
        BandVerdict::Down(reason) => Err(*reason),
    }
}

fn outcomes(a: &Assessment) -> (Outcome, Outcome) {
    (outcome(&a.mesh24()), outcome(&a.mesh5()))
}

/// `defaults.toml` with `[radio.<band>] <key> = value`.
fn defaults_with(band: &str, key: &str, value: toml::Value) -> String {
    let mut table: Table = toml::from_str(DEFAULTS).expect("fixture is TOML");
    table["radio"][band]
        .as_table_mut()
        .expect("band table")
        .insert(key.to_owned(), value);
    toml::to_string(&table).expect("serialisable")
}

#[test]
#[expect(clippy::too_many_lines, reason = "one table with a row per verdict")]
fn every_verdict_row_of_the_plan() {
    use AntennaFault::{NegativeFeedLoss, NegativeGain, NegativeGainAndFeedLoss};
    use DownReason::{Antenna, MountingForbids, MountingUnset, NotProvisioned};
    use PassphraseProblem::{Invalid, Missing};
    let ground = "[node]\nmounting = \"ground\"\n";
    let rows: [Row<'_>; 13] = [
        (
            "fresh node",
            None,
            None,
            Err(NotProvisioned(Unprovisioned::MeshNameAndPassphrase(
                Missing,
            ))),
            Err(NotProvisioned(Unprovisioned::MeshNameAndPassphrase(
                Missing,
            ))),
        ),
        (
            "mesh name without passphrase",
            Some(MESH.into()),
            None,
            Err(NotProvisioned(Unprovisioned::Passphrase(Missing))),
            Err(NotProvisioned(Unprovisioned::Passphrase(Missing))),
        ),
        (
            "passphrase without mesh name",
            None,
            Some(PASSPHRASE),
            Err(NotProvisioned(Unprovisioned::MeshName)),
            Err(NotProvisioned(Unprovisioned::MeshName)),
        ),
        (
            "short passphrase",
            Some(MESH.into()),
            Some(b"short"),
            Err(NotProvisioned(Unprovisioned::Passphrase(Invalid(
                PassphraseError::WrongLength(5),
            )))),
            Err(NotProvisioned(Unprovisioned::Passphrase(Invalid(
                PassphraseError::WrongLength(5),
            )))),
        ),
        (
            "provisioned, mounting unset",
            Some(MESH.into()),
            Some(PASSPHRASE),
            Ok(()),
            Err(MountingUnset),
        ),
        (
            "ground",
            Some(format!("{MESH}{ground}")),
            Some(PASSPHRASE),
            Ok(()),
            Ok(()),
        ),
        (
            "uas",
            Some(format!("{MESH}[node]\nmounting = \"uas\"\n")),
            Some(PASSPHRASE),
            Ok(()),
            Err(MountingForbids(Mounting::Uas)),
        ),
        (
            "negative mesh24 gain",
            Some(format!(
                "{MESH}{ground}[radio.mesh24]\nantenna_gain_dbi = -1.0\n"
            )),
            Some(PASSPHRASE),
            Err(Antenna(NegativeGain)),
            Ok(()),
        ),
        (
            "negative mesh5 feed loss",
            Some(format!(
                "{MESH}{ground}[radio.mesh5]\nfeed_loss_db = -0.5\n"
            )),
            Some(PASSPHRASE),
            Ok(()),
            Err(Antenna(NegativeFeedLoss)),
        ),
        (
            "both negative on mesh24",
            Some(format!(
                "{MESH}{ground}[radio.mesh24]\nantenna_gain_dbi = -1.0\nfeed_loss_db = -1.0\n"
            )),
            Some(PASSPHRASE),
            Err(Antenna(NegativeGainAndFeedLoss)),
            Ok(()),
        ),
        (
            "feed loss above 3 dB is clamped later, not rejected",
            Some(format!(
                "{MESH}{ground}[radio.mesh24]\nfeed_loss_db = 4.5\n"
            )),
            Some(PASSPHRASE),
            Ok(()),
            Ok(()),
        ),
        (
            "provisioning comes before antenna data",
            Some(format!("{ground}[radio.mesh24]\nantenna_gain_dbi = -1.0\n")),
            Some(PASSPHRASE),
            Err(NotProvisioned(Unprovisioned::MeshName)),
            Err(NotProvisioned(Unprovisioned::MeshName)),
        ),
        (
            "mounting comes before antenna data",
            Some(format!("{MESH}[radio.mesh5]\nantenna_gain_dbi = -1.0\n")),
            Some(PASSPHRASE),
            Ok(()),
            Err(MountingUnset),
        ),
    ];
    for (what, node, passphrase, mesh24, mesh5) in rows {
        let a = assess_node(node.as_deref(), passphrase);
        assert_eq!(outcomes(&a), (mesh24, mesh5), "{what}");
    }
}

#[test]
fn a_band_disabled_in_the_image_stays_down_before_anything_else() {
    let defaults = defaults_with("mesh5", "enabled", false.into());
    let ground = format!("{MESH}[node]\nmounting = \"ground\"\n");
    let a = assess_all(&defaults, Some(&ground), Some(PASSPHRASE), PROFILES);
    assert_eq!(outcomes(&a), (Ok(()), Err(DownReason::DisabledInImage)));
    let fresh = assess_all(&defaults, None, None, PROFILES);
    assert_eq!(outcome(&fresh.mesh5()), Err(DownReason::DisabledInImage));
}

#[test]
fn a_profile_requiring_a_callsign_needs_one_on_both_bands() {
    let mut profiles: Json = serde_json::from_str(PROFILES).expect("fixture is JSON");
    profiles["etsi"]["callsignId"] = Json::Bool(true);
    let profiles = profiles.to_string();
    let ground = "[node]\nmounting = \"ground\"\n";
    let without = assess_all(
        DEFAULTS,
        Some(&format!("{MESH}{ground}")),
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
        DEFAULTS,
        Some(&format!(
            "{MESH}[node]\nmounting = \"ground\"\ncallsign = \"IU0XYZ\"\n"
        )),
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
                &format!("{DEFAULTS}\n[mesh]\nname = \"alpha\"\n"),
                None,
                None,
                PROFILES,
            ),
            "defaults-toml-invalid",
        ),
        (
            "image without band switch",
            assess_all(
                &DEFAULTS.replacen("enabled = true\n", "", 1),
                None,
                None,
                PROFILES,
            ),
            "config-value-missing",
        ),
        (
            "broken profiles",
            assess_all(DEFAULTS, None, None, "{}"),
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
fn config_errors_keep_their_cause() {
    let a = assess_node(Some("[node\n"), None);
    let error = a.config().expect_err("syntax error");
    assert!(std::error::Error::source(error).is_some());
}

#[test]
fn a6_cases_of_the_nix_checks_give_the_same_verdict() {
    let cases: Vec<Json> = serde_json::from_str(A6_CASES).expect("fixture is JSON");
    assert_ne!(cases, Vec::<Json>::new(), "the fixture has cases");
    let ground = format!("{MESH}[node]\nmounting = \"ground\"\n");
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let fails_a6 = case["expect"]
            .as_array()
            .expect("expect")
            .iter()
            .any(|id| id == "A6");
        let mut defaults: Table = toml::from_str(DEFAULTS).expect("fixture is TOML");
        let mut touched = Vec::new();
        for (band, values) in case["radios"].as_object().expect("radios") {
            for (key, value) in values.as_object().expect("band values") {
                let key = match key.as_str() {
                    "antennaGainDbi" => "antenna_gain_dbi",
                    "feedLossDb" => "feed_loss_db",
                    other => panic!("{name}: unexpected key {other}"),
                };
                let value = toml::Value::Float(value.as_f64().expect("number"));
                defaults["radio"][band.as_str()]
                    .as_table_mut()
                    .expect("band")
                    .insert(key.to_owned(), value);
            }
            touched.push(band.parse::<Band>().expect("band name"));
        }
        let defaults = toml::to_string(&defaults).expect("serialisable");
        let a = assess_all(&defaults, Some(&ground), Some(PASSPHRASE), PROFILES);
        for band in Band::ALL {
            let verdict = match band {
                Band::Mesh24 => outcome(&a.mesh24()),
                Band::Mesh5 => outcome(&a.mesh5()),
            };
            let down_by_a6 = matches!(verdict, Err(reason) if reason.check() == Some(CheckId::A6));
            assert_eq!(
                down_by_a6,
                fails_a6 && touched.contains(&band),
                "{name}: {band}"
            );
            if !down_by_a6 {
                assert_eq!(verdict, Ok(()), "{name}: {band}");
            }
        }
    }
}

#[test]
fn a_running_band_carries_the_mesh_and_the_merged_settings() {
    let a = provisioned(
        "[node]\nmounting = \"ground\"\n[radio.mesh5]\nantenna_gain_dbi = 8.0\ntx_power_dbm = 17\n",
    );
    let BandVerdict::Run(mesh5) = a.mesh5() else {
        panic!("mesh5 runs")
    };
    assert_eq!(mesh5.mesh().id().as_str(), "skein-alpha");
    assert_eq!(
        mesh5.mesh().passphrase().expose_secret(),
        "correct horse battery"
    );
    assert_eq!(mesh5.settings().antenna_gain().value(), 8.0);
    assert_eq!(mesh5.settings().feed_loss().value(), 0.0, "default kept");
    assert_eq!(
        mesh5.settings().tx_request().map(crate::units::Dbm::value),
        Some(17.0)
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
    assert_eq!(mesh24.settings().antenna_gain().value(), 5.0, "default");
    assert_eq!(mesh24.rules().channel().number(), 1);

    let config = a.config().expect("readable");
    assert_eq!(config.profile(), ProfileName::Etsi);
    assert_eq!(config.mounting(), Some(Mounting::Ground));
    assert_eq!(config.mesh_name().map(MeshName::as_str), Some("alpha"));
    assert_eq!(config.node_id(), None);
}

#[test]
fn service_sections_merge_deeply_and_overrides_win() {
    let defaults = format!("{DEFAULTS}\n[gateway.nested]\nkeep = 1\nchange = 1\n");
    let node = format!(
        "{MESH}[cot]\nformat = \"xml\"\n[gateway]\nhealth_targets = [\"10.0.0.1\"]\n[gateway.nested]\nchange = 2\n"
    );
    let a = assess_all(&defaults, Some(&node), Some(PASSPHRASE), PROFILES);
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
fn load_treats_missing_operator_files_as_a_fresh_node() {
    let dir = std::env::temp_dir().join(format!("skein-config-load-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::write(dir.join("defaults.toml"), DEFAULTS).expect("write");
    std::fs::write(dir.join("profiles.json"), PROFILES).expect("write");
    let paths = Paths {
        defaults: dir.join("defaults.toml"),
        node: dir.join("node.toml"),
        passphrase: dir.join("mesh-passphrase"),
        profiles: dir.join("profiles.json"),
    };
    let fresh = load(&paths);
    assert_eq!(
        outcome(&fresh.mesh24()),
        Err(DownReason::NotProvisioned(
            Unprovisioned::MeshNameAndPassphrase(PassphraseProblem::Missing)
        ))
    );
    let broken = load(&Paths {
        defaults: dir.join("missing.toml"),
        ..paths
    });
    assert_eq!(
        broken.config().map(|_| ()).map_err(ConfigError::kind),
        Err("config-io")
    );
    std::fs::remove_dir_all(&dir).expect("cleanup");
}

/// Position of each variant in `ALL`; the exhaustive match stops compiling when one is added.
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

#[test]
fn mounting_and_section_names_round_trip() {
    for (i, m) in Mounting::ALL.into_iter().enumerate() {
        assert_eq!(mounting_index(m), i, "Mounting::ALL order");
        assert_eq!(m.as_str().parse(), Ok(m), "{m}");
    }
    for (i, s) in Section::ALL.into_iter().enumerate() {
        assert_eq!(section_index(s), i, "Section::ALL order");
        assert_eq!(s.as_str().parse(), Ok(s), "{s}");
    }
    assert!("Ground".parse::<Mounting>().is_err());
}

/// TOML for an optional value: the key line or nothing.
fn line(key: &str, value: Option<String>) -> String {
    value.map_or_default(|v| format!("{key} = {v}\n"))
}

proptest! {
    /// A value in node.toml wins over the default; a missing one keeps the default.
    #[test]
    fn merge_takes_the_override_else_the_default(
        d_id in proptest::option::of(1u8..=254), o_id in proptest::option::of(1u8..=254),
        d_mount in proptest::option::of(prop::sample::select(Mounting::ALL.to_vec())),
        o_mount in proptest::option::of(prop::sample::select(Mounting::ALL.to_vec())),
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
        prop_assert_eq!(band.antenna_gain_dbi.map(crate::units::Dbi::value), Some(o_gain.unwrap_or(5.0)));
        prop_assert_eq!(band.feed_loss_db.map(crate::units::Db::value), Some(o_loss.unwrap_or(0.0)));
        prop_assert_eq!(band.tx_power_dbm.map(crate::units::Dbm::value), o_tx.or(d_tx));
        prop_assert_eq!(merged.radio.get(Band::Mesh5).antenna_gain_dbi.map(crate::units::Dbi::value), Some(5.0));
    }

    /// Whatever node.toml and the passphrase file contain, a running band never breaks the
    /// provisioning rule, the mounting rules (A1, A4) or A6, and an unreadable node.toml runs nothing.
    #[test]
    fn no_band_runs_from_invalid_input(
        lines in prop::collection::vec(prop::sample::select(vec![
            "[mesh]\nname = \"alpha\"\n", "[mesh]\nname = \"\"\n",
            "[node]\nmounting = \"ground\"\n", "[node]\nmounting = \"uas\"\n", "[node]\nmounting = \"air\"\n",
            "[node]\nid = 7\n", "[node]\nid = 300\n", "[node]\nprofile = \"fcc\"\n",
            "[radio.mesh24]\nantenna_gain_dbi = -2.0\n", "[radio.mesh24]\nantenna_gain_dbi = 9.0\n",
            "[radio.mesh5]\nfeed_loss_db = -1.0\n", "[radio.mesh5]\nfeed_loss_db = 7.0\n",
            "[radio.mesh5]\nenabled = false\n", "[radio.mesh5]\ntx_power_dbm = 40\n",
            "[cot]\nformat = \"xml\"\n", "[bogus]\nx = 1\n", "garbage ===\n", "",
        ]), 0..6),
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
            match a.mesh24() { BandVerdict::Run(p) => Some((Band::Mesh24, p.mesh().clone(), p.settings())), BandVerdict::Down(_) => None },
            match a.mesh5() { BandVerdict::Run(p) => Some((Band::Mesh5, p.mesh().clone(), p.settings())), BandVerdict::Down(_) => None },
        ];
        for (band, mesh, settings) in plans.into_iter().flatten() {
            let config = config.expect("a running band implies a readable configuration");
            prop_assert!(settings.antenna_gain().value() >= 0.0, "{band}: A6 gain");
            prop_assert!(settings.feed_loss().value() >= 0.0, "{band}: A6 loss");
            let secret = mesh.passphrase().expose_secret();
            prop_assert!((8..=63).contains(&secret.len()) && secret.bytes().all(|b| (0x20..=0x7e).contains(&b)));
            prop_assert!(config.mesh_name().is_some());
            if band == Band::Mesh5 {
                // A1 and A4: mesh5 needs mounting = ground (etsi allows mesh24 for every mounting).
                prop_assert_eq!(config.mounting(), Some(Mounting::Ground));
            }
        }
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
