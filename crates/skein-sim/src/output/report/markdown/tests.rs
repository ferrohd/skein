// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the Markdown's text; `report.md` whole is tested with the report's files.

use rstest::rstest;

use super::*;

#[rstest]
#[case::plain_text("p(95) < 1.5", "p(95) < 1.5")]
#[case::a_pipe("a | b", "a \\| b")]
#[case::line_ends("two\nlines\r\n", "two lines  ")]
fn text_in_a_table_cell_keeps_to_its_cell(#[case] text: &str, #[case] expected: &str) {
    assert_eq!(cell(text), expected);
}

#[rstest]
#[case::plain_text("rate >= 0.9", "`rate >= 0.9`", "`rate >= 0.9`")]
#[case::a_backtick("a`b", "`` a`b ``", "`` a`b ``")]
#[case::a_pipe("x | y", "`x | y`", "`x \\| y`")]
fn inline_code_is_fenced_past_a_backtick_and_its_pipes_escaped_in_a_cell(
    #[case] text: &str,
    #[case] inline: &str,
    #[case] in_cell: &str,
) {
    assert_eq!(
        (code(text), code_cell(text)),
        (inline.to_owned(), in_cell.to_owned())
    );
}
