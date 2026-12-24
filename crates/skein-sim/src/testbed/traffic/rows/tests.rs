// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the flows' files.

use std::fs;

use super::super::Setting;
use super::*;
use crate::testbed::fakes::{run, still};

fn node(n: u8) -> NodeId {
    NodeId::new(n).expect("a node ID")
}

/// A probe, TCP bulk, CoT, TLS sessions and a video placeholder between nodes 1 and 4, which have
/// EUDs.
fn plans() -> Vec<FlowPlan> {
    let run = run(&format!(
        "{}eud = {{ attached = true }}\n{}eud = {{ attached = true }}\n\
         [[traffic]]\nkind = \"probe\"\nfrom = 1\nto = 4\n\
         [[traffic]]\nkind = \"bulk\"\nfrom = 4\nto = 1\nname = \"download\"\n\
         [[traffic]]\nkind = \"cot\"\nfrom = [1]\nevery_s = 30\nsize_b = 578\n\
         [[traffic]]\nkind = \"tcp_tls\"\nfrom = 1\nto = 4\nevery_s = 5\nsize_b = 16384\n\
         [[traffic]]\nkind = \"video_source\"\nnode = 4\n",
        still(1, 0.0),
        still(4, 100.0)
    ));
    FlowPlan::of(run.traffic(), &Setting::of(&run))
}

#[tokio::test]
async fn each_measured_flow_has_a_file_with_its_header_and_rows_to_the_microsecond() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path(), &plans()).expect("started");
    let ms = Duration::from_millis;
    for row in [
        Row::Datagram {
            t: ms(10_000),
            event: DatagramEvent::Sent {
                to: Destination::Node(node(4)),
            },
            sender: node(1),
            seq: 0,
            bytes: 64,
        },
        Row::Datagram {
            t: Duration::from_nanos(10_000_123_456),
            event: DatagramEvent::Received {
                by: node(4),
                sent: ms(10_000),
            },
            sender: node(1),
            seq: 0,
            bytes: 64,
        },
    ] {
        rows.send(0, row).await.expect("taken");
    }
    rows.flush().await.expect("taken");
    for row in [
        Row::Stream {
            t: ms(1500),
            event: StreamEvent::Connected,
            sender: node(4),
            receiver: node(1),
        },
        Row::Stream {
            t: ms(2500),
            event: StreamEvent::Received { bytes: 1_250_000 },
            sender: node(4),
            receiver: node(1),
        },
        Row::Stream {
            t: ms(3000),
            event: StreamEvent::Closed(CloseReason::Reset),
            sender: node(4),
            receiver: node(1),
        },
    ] {
        rows.send(1, row).await.expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    assert_eq!(
        fs::read_to_string(dir.path().join("probe-1.csv")).expect("the probe's file"),
        "t_s,event,sender,receiver,seq,bytes,sent_s\n\
         10.000000,sent,1,4,0,64,\n\
         10.000123,received,1,4,0,64,10.000000\n"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("download.csv")).expect("the stream's file"),
        "t_s,event,sender,receiver,bytes,reason\n\
         1.500000,connected,4,1,,\n\
         2.500000,received,4,1,1250000,\n\
         3.000000,closed,4,1,,reset\n"
    );
    let mut files: Vec<String> = fs::read_dir(dir.path())
        .expect("the directory")
        .map(|e| {
            e.expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    files.sort();
    assert_eq!(
        files,
        ["cot-3.csv", "download.csv", "probe-1.csv", "tcp-tls-4.csv"],
        "a placeholder has no file"
    );
}

#[tokio::test]
async fn a_datagram_sent_to_a_group_has_no_receiver_in_its_row() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path(), &plans()).expect("started");
    let ms = Duration::from_millis;
    for row in [
        Row::Datagram {
            t: ms(12_345),
            event: DatagramEvent::Sent {
                to: Destination::Group,
            },
            sender: node(1),
            seq: 3,
            bytes: 578,
        },
        Row::Datagram {
            t: ms(12_347),
            event: DatagramEvent::Received {
                by: node(4),
                sent: ms(12_345),
            },
            sender: node(1),
            seq: 3,
            bytes: 578,
        },
    ] {
        rows.send(2, row).await.expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    assert_eq!(
        fs::read_to_string(dir.path().join("cot-3.csv")).expect("the CoT's file"),
        "t_s,event,sender,receiver,seq,bytes,sent_s\n\
         12.345000,sent,1,,3,578,\n\
         12.347000,received,1,4,3,578,12.345000\n"
    );
}

#[tokio::test]
async fn a_session_has_a_row_with_the_times_it_reached_from_its_start() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path(), &plans()).expect("started");
    let ms = Duration::from_millis;
    let session = |number, outcome, progress, bytes, mss| Row::Session {
        t: ms(40_000 + 5000 * u64::from(number) + 300),
        sender: node(1),
        receiver: node(4),
        session: Session {
            number,
            outcome,
            started: ms(40_000 + 5000 * u64::from(number)),
            progress,
            bytes,
            mss,
        },
    };
    for row in [
        session(
            0,
            SessionOutcome::Completed,
            Progress::Answered {
                connect: ms(12),
                handshake: ms(40),
                first_byte: ms(61),
                last_byte: Duration::from_micros(250_500),
            },
            16_384,
            Some(1448),
        ),
        session(
            1,
            SessionOutcome::ConnectTimeout,
            Progress::Connecting,
            0,
            None,
        ),
        session(
            2,
            SessionOutcome::HandshakeTimeout,
            Progress::Connected { connect: ms(9) },
            0,
            Some(1448),
        ),
        session(
            3,
            SessionOutcome::TransferTimeout,
            Progress::Handshaken {
                connect: ms(9),
                handshake: ms(33),
            },
            0,
            Some(1448),
        ),
    ] {
        rows.send(3, row).await.expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    assert_eq!(
        fs::read_to_string(dir.path().join("tcp-tls-4.csv")).expect("the sessions' file"),
        "t_s,sender,receiver,session,outcome,started_s,connect_s,handshake_s,ttfb_s,ttlb_s,bytes,mss\n\
         40.300000,1,4,0,completed,40.000000,0.012000,0.040000,0.061000,0.250500,16384,1448\n\
         45.300000,1,4,1,connect-timeout,45.000000,,,,,0,\n\
         50.300000,1,4,2,handshake-timeout,50.000000,0.009000,,,,0,1448\n\
         55.300000,1,4,3,transfer-timeout,55.000000,0.009000,0.033000,,,0,1448\n"
    );
}

#[test]
fn a_file_that_exists_is_never_written_over() {
    let dir = tempfile::tempdir().expect("a directory");
    let earlier = dir.path().join("download.csv");
    fs::write(&earlier, "an earlier run's").expect("written");
    let refused = start(dir.path(), &plans());
    assert!(
        matches!(&refused, Err(CsvError::Io { path, .. }) if *path == earlier),
        "{refused:?}"
    );
    assert_eq!(
        fs::read_to_string(&earlier).expect("kept"),
        "an earlier run's"
    );
}

#[test]
fn every_event_is_read_by_its_name_and_written_with_it() {
    skein_common::name::assert_text_forms::<DatagramEventKind>(&["sent", "received"]);
    skein_common::name::assert_text_forms::<StreamEventKind>(&["connected", "received", "closed"]);
}

#[test]
fn every_session_outcome_is_read_by_its_name_and_written_with_it() {
    skein_common::name::assert_text_forms::<SessionOutcome>(&[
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
fn every_close_reason_is_read_by_its_name_and_written_with_it() {
    skein_common::name::assert_text_forms::<CloseReason>(&[
        "flow-ended",
        "reset",
        "aborted",
        "broken-pipe",
        "timed-out",
        "host-unreachable",
        "network-unreachable",
        "closed-by-peer",
        "io-error",
    ]);
}
