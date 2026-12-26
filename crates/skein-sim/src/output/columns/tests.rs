// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the columns a record names.

use std::collections::BTreeMap;

use rstest::rstest;
use serde::Deserialize;

use super::*;

#[test]
fn the_columns_are_the_fields_names_after_their_renames() {
    #[derive(Deserialize)]
    #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
    #[expect(dead_code, reason = "only its fields' names are read")]
    struct Renamed {
        t_s: u8,
        #[serde(rename = "who")]
        node: u8,
    }
    assert_eq!(columns::<Renamed>(), Ok(&["T_S", "who"][..]));
}

/// Two named fields.
#[derive(Deserialize)]
#[expect(dead_code, reason = "only its shape is read")]
struct Pair {
    first: u8,
    second: u8,
}

/// A record with a flattened field.
#[derive(Deserialize)]
#[expect(dead_code, reason = "only its shape is read")]
struct Flattened {
    t_s: u8,
    #[serde(flatten)]
    rest: Pair,
}

/// A record of unnamed fields.
#[derive(Deserialize)]
#[expect(dead_code, reason = "only its shape is read")]
struct Unnamed(u8, u8);

/// A record that is an enum.
#[derive(Deserialize)]
#[expect(dead_code, reason = "only its shape is read")]
enum Kinds {
    One { first: u8 },
    Other { second: u8 },
}

#[rstest]
#[case::a_flattened_field(columns::<Flattened>(), type_name::<Flattened>())]
#[case::unnamed_fields(columns::<Unnamed>(), type_name::<Unnamed>())]
#[case::an_enum(columns::<Kinds>(), type_name::<Kinds>())]
#[case::a_map(columns::<BTreeMap<String, u8>>(), type_name::<BTreeMap<String, u8>>())]
#[case::a_number(columns::<u8>(), "u8")]
fn a_record_that_is_not_a_struct_of_named_fields_names_no_columns(
    #[case] refused: Result<&[&str], NotAStruct>,
    #[case] record: &'static str,
) {
    assert_eq!(refused, Err(NotAStruct(record)));
}

#[test]
fn a_record_that_names_no_columns_is_named_in_its_refusal() {
    assert_eq!(
        columns::<u8>().map_err(|e| e.to_string()),
        Err("u8 is not a struct of named fields: it names no columns".to_owned())
    );
}
