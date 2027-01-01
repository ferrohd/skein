// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a daemon's logs: the filter `RUST_LOG` adds to (ADR-218, ADR-229), and the kinds'
//! labels.

use rstest::rstest;
use skein_common::testing::assert_text_forms;
use tracing::subscriber::NoSubscriber;
use tracing::{Dispatch, Level, enabled};

use super::*;

/// What passes the filter of `RUST_LOG=directives`: a line of this module at INFO, one at DEBUG,
/// and one of skein-radiod's at INFO and at DEBUG.
fn passes(directives: &str) -> (bool, bool, bool, bool) {
    let subscriber = tracing_subscriber::registry().with(filter(directives));
    // A second dispatcher, so each callsite asks this test's subscriber, not one cached before
    // (tracing-core's `Rebuilder::JustOne`), as skein-common's `testing::logged` does.
    let _second = Dispatch::new(NoSubscriber::default());
    tracing::subscriber::with_default(subscriber, || {
        (
            enabled!(Level::INFO),
            enabled!(Level::DEBUG),
            enabled!(target: "skein_radiod", Level::INFO),
            enabled!(target: "skein_radiod", Level::DEBUG),
        )
    })
}

#[rstest]
#[case::unset_or_empty("", (true, false, true, false))]
#[case::debug("debug", (true, true, true, true))]
#[case::warn_alone_replaces_the_floor("warn", (false, false, false, false))]
#[case::info_and_one_target_at_debug("info,skein_radiod=debug", (true, false, true, true))]
#[case::one_target_at_debug_keeps_the_rest_at_info("skein_radiod=debug", (true, false, true, true))]
#[case::one_target_off_silences_it_alone("skein_radiod=off", (true, false, false, false))]
#[case::a_directive_it_cannot_read_is_skipped("skein_radiod=loud", (true, false, true, false))]
fn the_filter_is_an_info_floor_rust_logs_directives_add_to(
    #[case] directives: &str,
    #[case] passed: (bool, bool, bool, bool),
) {
    assert_eq!(passes(directives), passed);
}

#[test]
fn log_error_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<LogErrorKind>(&["no-journal"]);
}
