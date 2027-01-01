// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the notices to the service manager: their datagrams' text, and the kind of a notice
//! that fails.

use std::io;

use rstest::rstest;
use skein_common::testing::assert_text_forms;

use super::*;

#[test]
fn notices_print_as_their_datagrams_assignments_and_parse_back() {
    assert_text_forms::<Notice>(&["READY=1", "STOPPING=1", "WATCHDOG=1"]);
}

#[test]
fn notify_error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<NotifyErrorKind>(&["notify-ready", "notify-stopping", "notify-watchdog"]);
}

#[rstest]
#[case::ready(Notice::Ready, NotifyErrorKind::Ready)]
#[case::stopping(Notice::Stopping, NotifyErrorKind::Stopping)]
#[case::watchdog(Notice::Watchdog, NotifyErrorKind::Watchdog)]
fn a_notice_that_fails_is_its_errors_kind(#[case] notice: Notice, #[case] kind: NotifyErrorKind) {
    let error = NotifyError::new(notice, io::Error::from(io::ErrorKind::ConnectionRefused));
    assert_eq!(error.kind(), kind);
}
