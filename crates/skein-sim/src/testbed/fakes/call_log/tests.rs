// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the fakes' call log and its rules.

use futures::FutureExt as _;
use skein_common::testing::node_id;

use super::*;

#[test]
fn a_rule_for_the_nth_occurrence_of_a_call_leaves_the_others_and_other_calls_alone() {
    let boot = |n| Call::BootContainer(node_id(n));
    let log = CallLog::with([Rule::fail(boot(4)).nth(2), Rule::fail(boot(7))]);
    let made: Vec<bool> = [boot(4), boot(7), boot(4), boot(4), boot(1)]
        .into_iter()
        .map(|call| {
            let made = log
                .call::<Refused>(call)
                .now_or_never()
                .expect("made at once");
            made.is_ok()
        })
        .collect();
    assert_eq!(made, [true, false, false, true, true]);
    assert_eq!(log.calls(), [boot(4), boot(7), boot(4), boot(4), boot(1)]);
}

#[test]
fn a_call_is_made_when_its_future_first_runs_and_one_never_run_is_never_made() {
    let log = CallLog::default();
    let never = log.call::<Refused>(Call::StopMedium);
    let made = log.call::<Refused>(Call::StartMedium(2));
    assert_eq!(log.calls(), []);
    made.now_or_never().expect("made at once").expect("made");
    drop(never);
    assert_eq!(log.calls(), [Call::StartMedium(2)]);
}
