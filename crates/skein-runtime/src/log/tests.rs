// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use skein_common::testing::assert_text_forms;

use super::*;

#[test]
fn log_error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<LogErrorKind>(&["no-journal"]);
}
