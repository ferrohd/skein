// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of where an error of a scenario file is reported, its line and column, and of its kind.

use rstest::rstest;
use skein_common::testing::assert_text_forms;

use super::*;
use crate::scenario::Scenario;
use crate::scenario::tests::HEAD;
use crate::testing::static_node;

#[rstest]
#[case::the_start(0, (1, 1))]
#[case::within_the_first_line(4, (1, 5))]
#[case::the_start_of_the_second_line(6, (2, 1))]
#[case::after_two_letters_of_two_bytes(13, (2, 6))]
fn positions_are_one_based_lines_and_columns_in_characters(
    #[case] offset: usize,
    #[case] expected: (usize, usize),
) {
    let text = "a = 1\nnämë = 2\n";
    assert_eq!(line_column(text, offset), expected);
}

#[test]
fn every_load_error_kind_is_read_by_its_label_and_written_with_it() {
    assert_text_forms::<LoadErrorKind>(&[
        "scenario-unreadable",
        "scenario-toml-invalid",
        "scenario-invalid",
    ]);
}

#[rstest]
#[case::not_toml("name = ".to_owned(), LoadErrorKind::TomlInvalid)]
#[case::an_unknown_key(format!("{HEAD}colour = \"blue\"\n"), LoadErrorKind::TomlInvalid)]
#[case::a_node_twice(
    format!("{HEAD}{}{}", static_node(1, 0.0), static_node(1, 10.0)),
    LoadErrorKind::Inconsistent
)]
fn a_text_that_is_no_scenario_is_refused_with_its_kind(
    #[case] text: String,
    #[case] kind: LoadErrorKind,
) {
    let error = Scenario::from_text(&text).expect_err("no scenario");
    assert_eq!(error.kind(), kind, "{error}");
}

#[test]
fn a_scenario_file_that_cannot_be_read_is_unreadable() {
    let dir = tempfile::tempdir().expect("a directory");
    let error = Scenario::load(&dir.path().join("none.toml")).expect_err("no file");
    assert_eq!(error.kind(), LoadErrorKind::Unreadable, "{error}");
}
