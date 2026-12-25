// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the flows' files.

use std::fs;

use skein_common::testing::{ms, node_id};
use skein_sim_model::testing::{flow_name, static_node};

use super::super::Setting;
use super::*;
use crate::testbed::csv::header;
use crate::testbed::fakes::run;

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
        static_node(1, 0.0),
        static_node(4, 100.0)
    ));
    FlowPlan::of(run.traffic(), &Setting::of(&run))
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "a datagram flow's and a stream flow's rows written, then read back"
)]
async fn each_measured_flow_has_a_file_with_its_header_and_rows_to_the_microsecond() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path(), &plans()).expect("started");
    for row in [
        Row::Datagram(Datagram {
            t: ms(10_000),
            event: DatagramEvent::Sent {
                to: Destination::Node(node_id(4)),
            },
            sender: node_id(1),
            seq: 0,
            bytes: 64,
        }),
        Row::Datagram(Datagram {
            t: Duration::from_nanos(10_000_123_456),
            event: DatagramEvent::Received {
                by: node_id(4),
                sent: ms(10_000),
            },
            sender: node_id(1),
            seq: 0,
            bytes: 64,
        }),
    ] {
        rows.send((FlowIndex(0), row)).await.expect("taken");
    }
    rows.flush().await.expect("taken");
    for row in [
        Row::Stream {
            t: ms(1500),
            event: StreamEvent::Connected,
            sender: node_id(4),
            receiver: node_id(1),
        },
        Row::Stream {
            t: ms(2500),
            event: StreamEvent::Received { bytes: 1_250_000 },
            sender: node_id(4),
            receiver: node_id(1),
        },
        Row::Stream {
            t: ms(3000),
            event: StreamEvent::Closed(CloseReason::Reset),
            sender: node_id(4),
            receiver: node_id(1),
        },
    ] {
        rows.send((FlowIndex(1), row)).await.expect("taken");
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
    // Read back as written, to the microsecond; of a stream, its seconds alone.
    assert_eq!(
        read(dir.path(), &flow_name("probe-1"), Measure::Datagrams).expect("read"),
        FlowRecords::Datagrams(vec![
            Datagram {
                t: ms(10_000),
                event: DatagramEvent::Sent {
                    to: Destination::Node(node_id(4)),
                },
                sender: node_id(1),
                seq: 0,
                bytes: 64,
            },
            Datagram {
                t: Duration::from_micros(10_000_123),
                event: DatagramEvent::Received {
                    by: node_id(4),
                    sent: ms(10_000),
                },
                sender: node_id(1),
                seq: 0,
                bytes: 64,
            },
        ])
    );
    assert_eq!(
        read(dir.path(), &flow_name("download"), Measure::Stream).expect("read"),
        FlowRecords::Stream(vec![StreamSecond {
            t: ms(2500),
            bytes: 1_250_000
        }])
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
    for row in [
        Row::Datagram(Datagram {
            t: ms(12_345),
            event: DatagramEvent::Sent {
                to: Destination::Group,
            },
            sender: node_id(1),
            seq: 3,
            bytes: 578,
        }),
        Row::Datagram(Datagram {
            t: ms(12_347),
            event: DatagramEvent::Received {
                by: node_id(4),
                sent: ms(12_345),
            },
            sender: node_id(1),
            seq: 3,
            bytes: 578,
        }),
    ] {
        rows.send((FlowIndex(2), row)).await.expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    assert_eq!(
        fs::read_to_string(dir.path().join("cot-3.csv")).expect("the CoT's file"),
        format!(
            "{}\n\
             12.345000,sent,1,,3,578,\n\
             12.347000,received,1,4,3,578,12.345000\n",
            header::<DatagramRecord<String>>()
        )
    );
    let read_back = read(dir.path(), &flow_name("cot-3"), Measure::Datagrams).expect("read");
    let FlowRecords::Datagrams(rows) = read_back else {
        panic!("{read_back:?}");
    };
    let events: Vec<DatagramEvent> = rows.iter().map(|row| row.event).collect();
    assert_eq!(
        events,
        [
            DatagramEvent::Sent {
                to: Destination::Group
            },
            DatagramEvent::Received {
                by: node_id(4),
                sent: ms(12_345)
            }
        ]
    );
}

#[tokio::test]
async fn a_session_has_a_row_with_the_times_it_reached_from_its_start() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) = start(dir.path(), &plans()).expect("started");
    let session = |number, outcome, progress, bytes, mss| Row::Session {
        t: ms(40_000 + 5000 * u64::from(number) + 300),
        sender: node_id(1),
        receiver: node_id(4),
        session: Session {
            number,
            outcome,
            started: ms(40_000 + 5000 * u64::from(number)),
            progress,
            bytes,
            mss,
        },
    };
    let written = [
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
    ];
    for row in written {
        rows.send((FlowIndex(3), row)).await.expect("taken");
    }
    drop(rows);
    writer.join().expect("written");
    let read_back = read(dir.path(), &flow_name("tcp-tls-4"), Measure::Sessions).expect("read");
    let FlowRecords::Sessions(sessions) = read_back else {
        panic!("{read_back:?}");
    };
    let written: Vec<Session> = written
        .into_iter()
        .map(|row| match row {
            Row::Session { session, .. } => session,
            Row::Datagram(_) | Row::Stream { .. } => unreachable!("sessions only"),
        })
        .collect();
    assert_eq!(sessions, written, "read back as written");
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
fn every_stream_event_is_read_by_its_name_and_written_with_it() {
    // The datagram events' and the session outcomes' text forms are the model's, tested there.
    skein_common::name::assert_text_forms::<StreamEventKind>(&["connected", "received", "closed"]);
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

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one table with a row per way for a flow's file to be refused"
)]
fn a_file_that_is_not_what_its_flow_writes_is_refused_at_its_row() {
    let datagrams = header::<DatagramRecord<String>>();
    let stream = header::<StreamRecord<String>>();
    let sessions = header::<SessionRecord<String>>();
    let dir = tempfile::tempdir().expect("a directory");
    for (case, measure, text, refusal) in [
        (
            "another flow's header",
            Measure::Datagrams,
            format!("{stream}\n"),
            "measurements-header",
        ),
        (
            "a column more",
            Measure::Datagrams,
            format!("{datagrams},extra\n"),
            "measurements-header",
        ),
        (
            "a time to the millisecond",
            Measure::Datagrams,
            format!("{datagrams}\n10.000,sent,1,4,0,64,\n"),
            "measurements-unreadable",
        ),
        (
            "a negative time",
            Measure::Datagrams,
            format!("{datagrams}\n-1.000000,sent,1,4,0,64,\n"),
            "measurements-unreadable",
        ),
        (
            "a row short of a column",
            Measure::Datagrams,
            format!("{datagrams}\n10.000000,sent,1,4,0,64\n"),
            "measurements-unreadable",
        ),
        (
            "an unknown event",
            Measure::Datagrams,
            format!("{datagrams}\n10.000000,lost,1,4,0,64,\n"),
            "measurements-row",
        ),
        (
            "node 0",
            Measure::Datagrams,
            format!("{datagrams}\n10.000000,sent,0,4,0,64,\n"),
            "measurements-row",
        ),
        (
            "node 255 as a receiver",
            Measure::Datagrams,
            format!("{datagrams}\n10.000000,sent,1,255,0,64,\n"),
            "measurements-row",
        ),
        (
            "a received datagram without its sending",
            Measure::Datagrams,
            format!("{datagrams}\n10.000000,received,1,4,0,64,\n"),
            "measurements-row",
        ),
        (
            "a received datagram without its receiver",
            Measure::Datagrams,
            format!("{datagrams}\n10.000000,received,1,,0,64,9.000000\n"),
            "measurements-row",
        ),
        (
            "a sent datagram with a sending",
            Measure::Datagrams,
            format!("{datagrams}\n10.000000,sent,1,4,0,64,9.000000\n"),
            "measurements-row",
        ),
        (
            "a second without its bytes",
            Measure::Stream,
            format!("{stream}\n2.000000,received,4,1,,\n"),
            "measurements-row",
        ),
        (
            "a closing without its reason",
            Measure::Stream,
            format!("{stream}\n2.000000,closed,4,1,,\n"),
            "measurements-row",
        ),
        (
            "a closing for an unknown reason",
            Measure::Stream,
            format!("{stream}\n2.000000,closed,4,1,,tired\n"),
            "measurements-row",
        ),
        (
            "a first byte without the handshake",
            Measure::Sessions,
            format!(
                "{sessions}\n1.000000,1,4,0,completed,0.000000,0.010000,,0.020000,0.030000,5,1448\n"
            ),
            "measurements-row",
        ),
        (
            "an unknown outcome",
            Measure::Sessions,
            format!("{sessions}\n1.000000,1,4,0,done,0.000000,,,,,0,\n"),
            "measurements-row",
        ),
    ] {
        let name = flow_name("f");
        fs::write(dir.path().join("f.csv"), &text).expect("written");
        let refused = read(dir.path(), &name, measure);
        assert_eq!(
            refused.as_ref().map_err(ReadError::kind).err(),
            Some(refusal),
            "{case}: {refused:?}"
        );
        if let Err(ReadError::Row { row, .. }) = refused {
            assert_eq!(row, 0, "{case}: the row after the header");
        }
    }
    fs::remove_file(dir.path().join("f.csv")).expect("removed");
    let missing = read(dir.path(), &flow_name("f"), Measure::Datagrams);
    assert_eq!(
        missing.as_ref().map_err(ReadError::kind).err(),
        Some("measurements-unreadable"),
        "{missing:?}"
    );
}
