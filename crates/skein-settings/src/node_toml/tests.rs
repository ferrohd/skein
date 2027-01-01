// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of [`NodeToml`]: it accepts exactly what the node's reading of the files accepts, its
//! errors point into the text, and it tells the mounting and the service sections.

use rstest::rstest;
use skein_common::error::HasKind;
use skein_common::radio::Mounting;

use crate::fixtures::DEFAULTS_TOML;
use crate::{NodeToml, Section, SettingsError, SettingsErrorKind, parse};

// Each text and whether the node reads it: valid ones, then one per way to be unreadable.
#[rstest]
#[case::an_empty_file(String::new(), true)]
#[case::a_node_id("[node]\nid = 7\n".to_owned(), true)]
#[case::a_mounting("[node]\nid = 7\nmounting = \"ground\"\n".to_owned(), true)]
#[case::a_mesh_name("[mesh]\nname = \"alpha\"\n".to_owned(), true)]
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
    let node_unreadable = matches!(
        parse(DEFAULTS_TOML, Some(&text)),
        Err(SettingsError::Node(_))
    );
    assert_eq!(!node_unreadable, readable, "the node's reading");
    match NodeToml::parse(text.clone()) {
        Ok(node_toml) => {
            assert!(readable, "NodeToml accepted an unreadable file");
            assert_eq!(node_toml.as_str(), text);
        }
        Err(error) => {
            assert!(!readable, "NodeToml refused a readable file");
            assert_eq!(SettingsError::from(error).kind(), SettingsErrorKind::Node);
        }
    }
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
fn a_node_toml_tells_its_mounting_and_sections() {
    let toml = NodeToml::parse(
        "[node]\nmounting = \"uas\"\n[gateway]\nuplink_enabled = true\n".to_owned(),
    )
    .expect("valid");
    assert_eq!(toml.mounting(), Some(Mounting::Uas));
    let gateway: toml::Table = toml
        .section(Section::Gateway)
        .expect("a table")
        .expect("gateway section");
    assert_eq!(
        gateway.get("uplink_enabled"),
        Some(&toml::Value::Boolean(true))
    );
    assert_eq!(
        toml.section::<toml::Table>(Section::Cot).expect("a table"),
        None
    );
    let empty = NodeToml::parse(String::new()).expect("valid");
    assert_eq!(empty.mounting(), None);
    assert_eq!(
        empty,
        NodeToml::parse(String::new()).expect("valid"),
        "equal texts"
    );
}
