// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the records' text forms and of a session's progress.

use std::fmt::Display;

use rstest::rstest;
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

/// Whether each session outcome is a completion, a row per outcome.
fn completions() -> Vec<(SessionOutcome, bool)> {
    vec![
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
    ]
}

/// The table checked whole: a row per outcome of `SessionOutcome::VARIANTS`, and each outcome's
/// one row is what `is_completed` says. The cases below are a test per outcome on top.
#[test]
fn every_session_outcome_but_completed_is_a_failure() {
    let completions = completions();
    assert_eq!(
        completions.len(),
        SessionOutcome::VARIANTS.len(),
        "every outcome"
    );
    for &outcome in SessionOutcome::VARIANTS {
        assert_eq!(
            outcome.is_completed(),
            one_row(&completions, outcome),
            "{outcome}"
        );
    }
}

#[rstest]
#[case::completed(SessionOutcome::Completed)]
#[case::connect_timeout(SessionOutcome::ConnectTimeout)]
#[case::handshake_timeout(SessionOutcome::HandshakeTimeout)]
#[case::transfer_timeout(SessionOutcome::TransferTimeout)]
#[case::bad_certificate(SessionOutcome::BadCertificate)]
#[case::tls_alert(SessionOutcome::TlsAlert)]
#[case::tls_error(SessionOutcome::TlsError)]
#[case::truncated(SessionOutcome::Truncated)]
#[case::wrong_length(SessionOutcome::WrongLength)]
#[case::refused(SessionOutcome::Refused)]
#[case::reset(SessionOutcome::Reset)]
#[case::aborted(SessionOutcome::Aborted)]
#[case::broken_pipe(SessionOutcome::BrokenPipe)]
#[case::host_unreachable(SessionOutcome::HostUnreachable)]
#[case::network_unreachable(SessionOutcome::NetworkUnreachable)]
#[case::io_error(SessionOutcome::IoError)]
fn a_session_outcome_is_a_completion_only_when_completed(#[case] outcome: SessionOutcome) {
    assert_eq!(outcome.is_completed(), one_row(&completions(), outcome));
}

#[rstest]
#[case::connecting(Progress::Connecting)]
#[case::connected(Progress::Connected { connect: ms(9) })]
#[case::handshaken(Progress::Handshaken {
    connect: ms(9),
    handshake: ms(33),
})]
#[case::answered(Progress::Answered {
    connect: ms(9),
    handshake: ms(33),
    first_byte: ms(40),
    last_byte: ms(250),
})]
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

#[test]
fn every_peer_link_state_is_read_by_its_iw_name_and_written_with_it() {
    assert_text_forms::<PeerLink>(&[
        "LISTEN", "OPN_SNT", "OPN_RCVD", "CNF_RCVD", "ESTAB", "HOLDING", "BLOCKED",
    ]);
}
