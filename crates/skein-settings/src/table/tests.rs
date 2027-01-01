// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the sections read as tables only (07 §9, #500, #549): an array or a datetime is
//! refused at the value, naming the section, in `node.toml` and in `defaults.toml`, by
//! [`NodeToml`] and by the node's reading of both files alike; every other form keeps serde's
//! error. Of two errors, the first in toml's key order is reported, and a table holding toml's
//! private datetime key is refused as a datetime (#873, ADR-190 item 8).

use rstest::rstest;
use skein_common::error::HasKind;
use strum::VariantArray;

use crate::fixtures::DEFAULTS_TOML;
use crate::{NodeToml, NodeTomlError, Section, SettingsError, SettingsErrorKind, parse};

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
    let reading = parse(DEFAULTS_TOML, Some(text));
    let Err(failed @ SettingsError::Node(read)) = &reading else {
        panic!("{:?}", reading.as_ref().err());
    };
    assert_eq!(failed.kind(), SettingsErrorKind::Node);
    for error in [&parsed, read] {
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
    let reading = parse(text, None);
    let Err(error @ SettingsError::Defaults(cause)) = &reading else {
        panic!("{:?}", reading.as_ref().err());
    };
    assert_eq!(error.kind(), SettingsErrorKind::Defaults);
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
        let reading = parse(DEFAULTS_TOML, Some(&text));
        let Err(failed @ SettingsError::Node(read)) = &reading else {
            panic!("{key}: {:?}", reading.as_ref().err());
        };
        assert_eq!(failed.kind(), SettingsErrorKind::Node, "{key}");
        for error in [&parsed, read] {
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
        let reading = parse(&text, None);
        let Err(error @ SettingsError::Defaults(cause)) = &reading else {
            panic!("{key}: {:?}", reading.as_ref().err());
        };
        assert_eq!(error.kind(), SettingsErrorKind::Defaults, "{key}");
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

/// `text`'s error, the same from [`NodeToml`] and from the node's reading of both files: its
/// message and the text it points at.
#[track_caller]
fn node_toml_error(text: &str) -> (String, Option<&str>) {
    let parsed = NodeToml::parse(text.to_owned()).expect_err("refused");
    let reading = parse(DEFAULTS_TOML, Some(text));
    let Err(SettingsError::Node(read)) = &reading else {
        panic!("{:?}", reading.as_ref().err());
    };
    let at = |error: &NodeTomlError| error.span().map(|span| &text[span]);
    assert_eq!(
        (parsed.message(), at(&parsed)),
        (read.message(), at(read)),
        "NodeToml and the node's reading"
    );
    (parsed.message().to_owned(), at(&parsed))
}

// Each file has two errors. toml's map is a `BTreeMap` without `preserve_order`, so in key order,
// not the file's, and the sections are read in that order: the first error in key order is
// reported, whichever the file writes first (the crate's AGENTS.md, ADR-190 item 8). At each level,
// an unknown key and a section's shape error are each reported first when they sort first. A check
// of the sections' shapes before they are read would not keep this order (#873).
#[rstest]
#[case::an_unknown_key_in_node_before_an_array_at_radio(
    "radio = [1]\n[node]\nmountng = \"ground\"\n",
    "mountng",
    "unknown field `mountng`, expected one of `id`, `callsign`, `profile`, `mounting`"
)]
#[case::an_unknown_key_in_radio_before_an_array_at_a_band(
    "radio = { mesh24 = [1], foo = 1 }\n",
    "foo",
    "unknown field `foo`, expected `mesh24` or `mesh5`"
)]
#[case::an_array_at_a_band_before_an_unknown_key_in_radio(
    "radio = { mesh5 = [1], zzz = 1 }\n",
    "[1]",
    "invalid type: sequence, expected the [radio.mesh5] table"
)]
#[case::an_array_of_service_tables_before_an_unknown_key_in_node(
    "[node]\nmountng = \"ground\"\n[[cot]]\nx = 1\n",
    "[[cot]]",
    "invalid type: sequence, expected a map"
)]
fn of_two_errors_the_first_in_key_order_is_reported(
    #[case] text: &str,
    #[case] at: &str,
    #[case] message: &str,
) {
    assert_eq!(node_toml_error(text), (message.to_owned(), Some(at)));
}

// toml's serde layer reads a table whose one key is its private datetime key, written quoted, as a
// datetime, so the section refuses it as one, at the key or the header (`table.rs`'s
// `DATETIME_KEY`, #873). This pins today's reading of an input no operator writes: a change that
// reads it otherwise does so on purpose and updates `DATETIME_KEY`'s doc with it. The key's value
// must be a valid datetime string, which toml parses as one: with any other string, the error would
// be toml's own.
#[rstest]
#[case::a_struct_section(
    "node = { \"$__toml_private_datetime\" = \"1979-05-27\" }\n",
    "\"$__toml_private_datetime\"",
    "invalid type: datetime, expected the [node] table"
)]
#[case::a_service_section(
    "[gateway]\n\"$__toml_private_datetime\" = \"07:32:00\"\n",
    "[gateway]",
    "invalid type: datetime, expected the [gateway] table"
)]
fn a_table_holding_tomls_private_datetime_key_is_refused_as_a_datetime(
    #[case] text: &str,
    #[case] at: &str,
    #[case] message: &str,
) {
    assert_eq!(node_toml_error(text), (message.to_owned(), Some(at)));
}
