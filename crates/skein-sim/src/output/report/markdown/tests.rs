// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the Markdown's text; `report.md` whole is tested with the report's files.

use super::*;

#[test]
fn text_in_a_table_cell_keeps_to_its_cell() {
    for (text, expected) in [
        ("p(95) < 1.5", "p(95) < 1.5"),
        ("a | b", "a \\| b"),
        ("two\nlines\r\n", "two lines  "),
    ] {
        assert_eq!(cell(text), expected, "{text:?}");
    }
}

#[test]
fn inline_code_is_fenced_past_a_backtick_and_its_pipes_escaped_in_a_cell() {
    for (text, inline, in_cell) in [
        ("rate >= 0.9", "`rate >= 0.9`", "`rate >= 0.9`"),
        ("a`b", "`` a`b ``", "`` a`b ``"),
        ("x | y", "`x | y`", "`x \\| y`"),
    ] {
        assert_eq!(
            (code(text), code_cell(text)),
            (inline.to_owned(), in_cell.to_owned()),
            "{text:?}"
        );
    }
}
