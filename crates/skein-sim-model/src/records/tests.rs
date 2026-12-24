// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the records' text forms and of a session's progress.

use skein_common::name::assert_text_forms;

use super::*;

#[test]
fn every_datagram_event_and_session_outcome_is_read_by_its_name_and_written_with_it() {
    assert_text_forms::<DatagramEventKind>(&["sent", "received"]);
    assert_text_forms::<SessionOutcome>(&[
        "completed",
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

#[test]
fn a_sessions_progress_reads_back_from_its_times_and_a_step_without_the_one_before_is_refused() {
    let ms = Duration::from_millis;
    for progress in [
        Progress::Connecting,
        Progress::Connected { connect: ms(9) },
        Progress::Handshaken {
            connect: ms(9),
            handshake: ms(33),
        },
        Progress::Answered {
            connect: ms(9),
            handshake: ms(33),
            first_byte: ms(40),
            last_byte: ms(250),
        },
    ] {
        assert_eq!(Progress::of_times(progress.times()), Some(progress));
    }
    for times in [
        [None, Some(ms(33)), None, None],
        [Some(ms(9)), None, Some(ms(40)), Some(ms(250))],
        [Some(ms(9)), Some(ms(33)), Some(ms(40)), None],
        [Some(ms(9)), Some(ms(33)), None, Some(ms(250))],
    ] {
        assert_eq!(Progress::of_times(times), None, "{times:?}");
    }
}
