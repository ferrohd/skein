// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the node settings that need their parts: a section read as a table, the merge of the
//! two files, and the files' read. The settings' errors and values as the validator reports them
//! are tested with it.

use std::path::Path;

use proptest::prelude::*;
use skein_common::error::HasKind;
use skein_common::testing::assert_text_forms;
use strum::VariantArray;

use super::*;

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

/// TOML for an optional value: the key line or nothing.
fn line(key: &str, value: Option<String>) -> String {
    value.map_or_default(|v| format!("{key} = {v}\n"))
}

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
}

/// A `defaults.toml` with the values the settings require.
const DEFAULTS: &str = "[node]\nprofile = \"etsi\"\n\
    [radio.mesh24]\nenabled = true\nantenna_gain_dbi = 3.0\nfeed_loss_db = 0.0\n\
    [radio.mesh5]\nenabled = true\nantenna_gain_dbi = 5.0\nfeed_loss_db = 0.0\n";

#[test]
fn load_reads_both_files_takes_no_node_toml_as_a_fresh_node_and_names_the_file_it_cannot_read() {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = tmp.path();
    std::fs::write(dir.join("defaults.toml"), DEFAULTS).expect("write");
    let paths = Paths {
        defaults: dir.join("defaults.toml"),
        node: dir.join("node.toml"),
    };
    let fresh = load(&paths).expect("no node.toml is a fresh node");
    assert_eq!((fresh.node_id(), fresh.mesh_name()), (None, None));
    std::fs::write(&paths.node, "[node]\nid = 7\n").expect("write");
    let provisioned = load(&paths).expect("both files");
    assert_eq!(provisioned.node_id().map(NodeId::get), Some(7));
    assert_eq!(provisioned.profile().ok(), Some(ProfileName::Etsi));
    let unreadable = |paths: &Paths| {
        load(paths)
            .map(|_| ())
            .map_err(|e| (e.kind(), e.to_string()))
    };
    let node_is_a_directory = Paths {
        node: dir.to_owned(),
        ..paths.clone()
    };
    assert_eq!(
        unreadable(&node_is_a_directory),
        Err((
            SettingsErrorKind::Io,
            format!("cannot read {}", dir.display())
        ))
    );
    let no_defaults = Paths {
        defaults: dir.join("absent.toml"),
        ..node_is_a_directory
    };
    assert_eq!(
        unreadable(&no_defaults),
        Err((
            SettingsErrorKind::Io,
            format!("cannot read {}", Path::new(&no_defaults.defaults).display())
        )),
        "defaults.toml is read first"
    );
    std::fs::write(&paths.node, b"[node]\nid = \xff\n").expect("write");
    assert_eq!(
        unreadable(&paths),
        Err((
            SettingsErrorKind::Io,
            format!("cannot read {}", Path::new(&paths.node).display())
        )),
        "a node.toml that is not UTF-8"
    );
}

/// `node.toml`'s bytes come whole, whatever they hold: its revision is theirs (ADR-182 item 4).
#[test]
fn node_toml_is_read_as_its_bytes_and_their_text() {
    let tmp = tempfile::tempdir().expect("a directory");
    let path = tmp.path().join("node.toml");
    assert!(read_node(&path).expect("no node.toml").is_none());
    std::fs::write(&path, b"id = \xff").expect("write");
    let node = read_node(&path).expect("read").expect("a node.toml");
    assert_eq!(node.as_bytes(), b"id = \xff");
    let error = node.to_str().expect_err("not UTF-8");
    assert_eq!(error.kind(), SettingsErrorKind::Io);
    std::fs::write(&path, "[node]\nid = 7\n").expect("write");
    let node = read_node(&path).expect("read").expect("a node.toml");
    assert_eq!(node.to_str().ok(), Some("[node]\nid = 7\n"));
}

/// Position of each variant in `VARIANTS`; the exhaustive match stops compiling when one is added.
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

fn radio_key_index(k: RadioKey) -> usize {
    match k {
        RadioKey::Enabled => 0,
        RadioKey::AntennaGainDbi => 1,
        RadioKey::FeedLossDb => 2,
    }
}

#[test]
fn section_and_key_names_round_trip() {
    for (i, &s) in Section::VARIANTS.iter().enumerate() {
        assert_eq!(section_index(s), i, "Section::VARIANTS order");
    }
    assert_text_forms::<Section>(&["cot", "ptt", "audio", "video", "qos", "gateway", "eud"]);
    for (i, &k) in RadioKey::VARIANTS.iter().enumerate() {
        assert_eq!(radio_key_index(k), i, "RadioKey::VARIANTS order");
    }
    assert_text_forms::<RadioKey>(&["enabled", "antenna_gain_dbi", "feed_loss_db"]);
}

/// Position of each variant in `VARIANTS`; the exhaustive match stops compiling when one is added.
fn settings_error_kind_index(kind: SettingsErrorKind) -> usize {
    match kind {
        SettingsErrorKind::Defaults => 0,
        SettingsErrorKind::Node => 1,
        SettingsErrorKind::Missing => 2,
        SettingsErrorKind::Io => 3,
    }
}

#[test]
fn settings_error_kinds_print_as_their_labels_and_parse_back() {
    for (i, &kind) in SettingsErrorKind::VARIANTS.iter().enumerate() {
        assert_eq!(
            settings_error_kind_index(kind),
            i,
            "SettingsErrorKind::VARIANTS order"
        );
    }
    assert_text_forms::<SettingsErrorKind>(&[
        "defaults-toml-invalid",
        "node-toml-invalid",
        "config-value-missing",
        "config-io",
    ]);
}
