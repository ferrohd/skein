// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the records' text forms and of a session's progress.

use std::fmt::Display;

use proptest::prelude::*;
use rstest::rstest;
use skein_common::testing::assert_text_forms;
use skein_common::testing::ms;
use strum::VariantArray;

use super::*;

#[test]
fn every_datagram_event_and_session_failure_is_read_by_its_name_and_written_with_it() {
    assert_text_forms::<DatagramEventKind>(&["sent", "received"]);
    assert_text_forms::<SessionFailure>(&[
        "connect-timeout",
        "handshake-timeout",
        "transfer-timeout",
        "bad-certificate",
        "tls-alert",
        "tls-error",
        "truncated",
        "wrong-length",
        "refused",
        "reset",
        "aborted",
        "broken-pipe",
        "host-unreachable",
        "network-unreachable",
        "io-error",
    ]);
}

/// `rows`' value for `key`, from its one row; a missing or a second row fails.
fn one_row<K, V>(rows: &[(K, V)], key: K) -> V
where
    K: Copy + PartialEq + Display,
    V: Copy,
{
    let mut found = rows.iter().filter(|&&(k, _)| k == key);
    let (_, value) = found.next().unwrap_or_else(|| panic!("no row for {key}"));
    assert!(found.next().is_none(), "one row for {key}");
    *value
}

/// When a session that got through every step got there.
fn answered() -> Answered {
    Answered {
        connect: ms(9),
        handshake: ms(33),
        first_byte: ms(40),
        last_byte: ms(250),
    }
}

/// How far a session may get.
fn progresses() -> [Progress; 4] {
    [
        Progress::Connecting,
        Progress::Connected { connect: ms(9) },
        Progress::Handshaken {
            connect: ms(9),
            handshake: ms(33),
        },
        Progress::Answered(answered()),
    ]
}

/// Every end a row may say reads back from its `outcome` and its times: `completed` with every
/// time, each failure wherever it stopped. Only `completed` is a completion.
#[test]
fn a_sessions_end_reads_back_from_its_outcome_and_times() {
    let failures = SessionFailure::VARIANTS.iter().flat_map(|&failure| {
        progresses().map(move |progress| SessionEnd::Failed { failure, progress })
    });
    for end in std::iter::once(SessionEnd::Completed(answered())).chain(failures) {
        assert_eq!(
            SessionEnd::read(end.outcome(), end.progress()),
            Ok(end),
            "{end:?}"
        );
        assert_eq!(
            end.is_completed(),
            end.outcome() == SessionEnd::COMPLETED,
            "{end:?}"
        );
    }
}

#[rstest]
#[case::connecting(progresses()[0])]
#[case::connected(progresses()[1])]
#[case::handshaken(progresses()[2])]
fn a_completed_session_without_every_time_is_refused(#[case] progress: Progress) {
    assert_eq!(
        SessionEnd::read(SessionEnd::COMPLETED, progress),
        Err(SessionEndError::NotAnswered)
    );
}

#[test]
fn an_outcome_that_is_no_label_is_refused() {
    assert!(matches!(
        SessionEnd::read("done", Progress::Connecting),
        Err(SessionEndError::Outcome(_))
    ));
}

#[rstest]
#[case::connecting(Progress::Connecting)]
#[case::connected(Progress::Connected { connect: ms(9) })]
#[case::handshaken(Progress::Handshaken {
    connect: ms(9),
    handshake: ms(33),
})]
#[case::answered(Progress::Answered(answered()))]
fn a_sessions_progress_reads_back_from_its_times(#[case] progress: Progress) {
    assert_eq!(Progress::of_times(progress.times()), Some(progress));
}

#[rstest]
#[case::a_handshake_without_a_connect([None, Some(ms(33)), None, None])]
#[case::a_first_byte_without_a_handshake([Some(ms(9)), None, Some(ms(40)), Some(ms(250))])]
#[case::a_first_byte_without_a_last_byte([Some(ms(9)), Some(ms(33)), Some(ms(40)), None])]
#[case::a_last_byte_without_a_first_byte([Some(ms(9)), Some(ms(33)), None, Some(ms(250))])]
fn a_sessions_step_without_the_one_before_is_refused(#[case] times: [Option<Duration>; 4]) {
    assert_eq!(Progress::of_times(times), None);
}

#[test]
fn every_airtime_category_is_written_and_read_by_its_name() {
    assert_text_forms::<AirtimeCategory>(&[
        "beacon",
        "peering",
        "management",
        "elp",
        "elp-probe",
        "ogm",
        "gossip",
        "gossip-copy",
        "gossip-flood",
        "flood",
        "multicast",
        "multicast-copy",
        "data",
        "fragment",
        "batman-other",
        "non-batman",
        "undecrypted",
        "other",
    ]);
}

#[test]
fn control_is_req_net_06s_list_and_floods_count_beside_it() {
    let shares = [
        (AirtimeCategory::Beacon, AirtimeShare::Control),
        (AirtimeCategory::Peering, AirtimeShare::Control),
        (AirtimeCategory::Management, AirtimeShare::Rest),
        (AirtimeCategory::Elp, AirtimeShare::Control),
        (AirtimeCategory::ElpProbe, AirtimeShare::Control),
        (AirtimeCategory::Ogm, AirtimeShare::Control),
        (AirtimeCategory::Gossip, AirtimeShare::Control),
        (AirtimeCategory::GossipCopy, AirtimeShare::Control),
        (AirtimeCategory::GossipFlood, AirtimeShare::Control),
        (AirtimeCategory::Flood, AirtimeShare::Flood),
        (AirtimeCategory::Multicast, AirtimeShare::Rest),
        (AirtimeCategory::MulticastCopy, AirtimeShare::Rest),
        (AirtimeCategory::Data, AirtimeShare::Rest),
        (AirtimeCategory::Fragment, AirtimeShare::Rest),
        (AirtimeCategory::BatmanOther, AirtimeShare::Rest),
        (AirtimeCategory::NonBatman, AirtimeShare::Rest),
        (AirtimeCategory::Undecrypted, AirtimeShare::Rest),
        (AirtimeCategory::Other, AirtimeShare::Rest),
    ];
    assert_eq!(
        shares.len(),
        AirtimeCategory::VARIANTS.len(),
        "every category"
    );
    for &category in AirtimeCategory::VARIANTS {
        assert_eq!(category.share(), one_row(&shares, category), "{category}");
    }
}

/// A time of a session's step.
fn step_time() -> impl Strategy<Value = Duration> {
    any::<u64>().prop_map(Duration::from_nanos)
}

/// A session's progress: each step it reached, each with a time.
fn progress() -> impl Strategy<Value = Progress> {
    prop_oneof![
        Just(Progress::Connecting),
        step_time().prop_map(|connect| Progress::Connected { connect }),
        (step_time(), step_time())
            .prop_map(|(connect, handshake)| Progress::Handshaken { connect, handshake }),
        (step_time(), step_time(), step_time(), step_time()).prop_map(
            |(connect, handshake, first_byte, last_byte)| {
                Progress::Answered(Answered {
                    connect,
                    handshake,
                    first_byte,
                    last_byte,
                })
            }
        ),
    ]
}

proptest! {
    #[test]
    fn a_progress_reads_back_from_its_times(progress in progress()) {
        prop_assert_eq!(Progress::of_times(progress.times()), Some(progress));
    }

    #[test]
    fn times_that_read_as_a_progress_are_its_times(
        times in prop::array::uniform4(prop::option::of(step_time())),
    ) {
        prop_assert!(Progress::of_times(times).is_none_or(|progress| progress.times() == times));
    }
}
