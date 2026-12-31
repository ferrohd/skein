// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of where an error of a scenario file is reported: its line and column.

use rstest::rstest;

use super::*;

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
