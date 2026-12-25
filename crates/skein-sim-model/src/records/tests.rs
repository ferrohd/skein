// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the records' text forms and of a session's progress.

use skein_common::name::assert_text_forms;
use skein_common::testing::ms;
use strum::VariantArray;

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
fn every_session_outcome_but_completed_is_a_failure() {
    let completions = [
        (SessionOutcome::Completed, true),
        (SessionOutcome::ConnectTimeout, false),
        (SessionOutcome::HandshakeTimeout, false),
        (SessionOutcome::TransferTimeout, false),
        (SessionOutcome::BadCertificate, false),
        (SessionOutcome::TlsAlert, false),
        (SessionOutcome::TlsError, false),
        (SessionOutcome::Truncated, false),
        (SessionOutcome::WrongLength, false),
        (SessionOutcome::Refused, false),
        (SessionOutcome::Reset, false),
        (SessionOutcome::Aborted, false),
        (SessionOutcome::BrokenPipe, false),
        (SessionOutcome::HostUnreachable, false),
        (SessionOutcome::NetworkUnreachable, false),
        (SessionOutcome::IoError, false),
    ];
    assert_eq!(
        completions.len(),
        SessionOutcome::VARIANTS.len(),
        "every outcome"
    );
    for (outcome, completed) in completions {
        assert_eq!(outcome.is_completed(), completed, "{outcome}");
    }
}

#[test]
fn a_sessions_progress_reads_back_from_its_times_and_a_step_without_the_one_before_is_refused() {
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
    for (category, share) in shares {
        assert_eq!(category.share(), share, "{category}");
    }
}

#[test]
fn every_peer_link_state_is_read_by_its_iw_name_and_written_with_it() {
    assert_text_forms::<PeerLink>(&[
        "LISTEN", "OPN_SNT", "OPN_RCVD", "CNF_RCVD", "ESTAB", "HOLDING", "BLOCKED",
    ]);
}
