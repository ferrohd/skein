// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the flows' files.

use std::fs;

use rstest::rstest;
use skein_common::testing::{ms, node_id};
use skein_sim_model::testing::{flow_name, static_node};

use super::super::Setting;
use super::*;
use crate::output::columns::testing::header;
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
    FlowPlan::of(run.flows(), &Setting::of(&run))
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
        rows.send((FlowIndex::from(0), row)).await.expect("taken");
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
        rows.send((FlowIndex::from(1), row)).await.expect("taken");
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
        rows.send((FlowIndex::from(2), row)).await.expect("taken");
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
    let session = |number, end, bytes, mss| Row::Session {
        t: ms(40_000 + 5000 * u64::from(number) + 300),
        sender: node_id(1),
        receiver: node_id(4),
        session: Session {
            number,
            started: ms(40_000 + 5000 * u64::from(number)),
            end,
            bytes,
            mss,
        },
    };
    let failed = |failure, progress| SessionEnd::Failed { failure, progress };
    let written = [
        session(
            0,
            SessionEnd::Completed(Answered {
                connect: ms(12),
                handshake: ms(40),
                first_byte: ms(61),
                last_byte: Duration::from_micros(250_500),
            }),
            16_384,
            Some(1448),
        ),
        session(
            1,
            failed(SessionFailure::ConnectTimeout, Progress::Connecting),
            0,
            None,
        ),
        session(
            2,
            failed(
                SessionFailure::HandshakeTimeout,
                Progress::Connected { connect: ms(9) },
            ),
            0,
            Some(1448),
        ),
        session(
            3,
            failed(
                SessionFailure::TransferTimeout,
                Progress::Handshaken {
                    connect: ms(9),
                    handshake: ms(33),
                },
            ),
            0,
            Some(1448),
        ),
    ];
    for row in written {
        rows.send((FlowIndex::from(3), row)).await.expect("taken");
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
    skein_common::testing::assert_text_forms::<StreamEventKind>(&[
        "connected",
        "received",
        "closed",
    ]);
}

#[test]
fn every_close_reason_is_read_by_its_name_and_written_with_it() {
    skein_common::testing::assert_text_forms::<CloseReason>(&[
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

/// A datagram flow's header.
fn datagrams_header() -> String {
    header::<DatagramRecord<String>>()
}

/// A stream flow's header.
fn stream_header() -> String {
    header::<StreamRecord<String>>()
}

/// A session flow's header.
fn sessions_header() -> String {
    header::<SessionRecord<String>>()
}

#[rstest]
#[case::another_flows_header(
    Measure::Datagrams,
    format!("{stream}\n", stream = stream_header()),
    "measurements-header"
)]
#[case::a_column_more(
    Measure::Datagrams,
    format!("{datagrams},extra\n", datagrams = datagrams_header()),
    "measurements-header"
)]
#[case::a_time_to_the_millisecond(
    Measure::Datagrams,
    format!("{datagrams}\n10.000,sent,1,4,0,64,\n", datagrams = datagrams_header()),
    "measurements-unreadable"
)]
#[case::a_negative_time(
    Measure::Datagrams,
    format!("{datagrams}\n-1.000000,sent,1,4,0,64,\n", datagrams = datagrams_header()),
    "measurements-unreadable"
)]
#[case::a_row_short_of_a_column(
    Measure::Datagrams,
    format!("{datagrams}\n10.000000,sent,1,4,0,64\n", datagrams = datagrams_header()),
    "measurements-unreadable"
)]
#[case::an_unknown_event(
    Measure::Datagrams,
    format!("{datagrams}\n10.000000,lost,1,4,0,64,\n", datagrams = datagrams_header()),
    "measurements-row"
)]
#[case::node_0(
    Measure::Datagrams,
    format!("{datagrams}\n10.000000,sent,0,4,0,64,\n", datagrams = datagrams_header()),
    "measurements-row"
)]
#[case::node_255_as_a_receiver(
    Measure::Datagrams,
    format!("{datagrams}\n10.000000,sent,1,255,0,64,\n", datagrams = datagrams_header()),
    "measurements-row"
)]
#[case::a_received_datagram_without_its_sending(
    Measure::Datagrams,
    format!("{datagrams}\n10.000000,received,1,4,0,64,\n", datagrams = datagrams_header()),
    "measurements-row"
)]
#[case::a_received_datagram_without_its_receiver(
    Measure::Datagrams,
    format!(
        "{datagrams}\n10.000000,received,1,,0,64,9.000000\n",
        datagrams = datagrams_header()
    ),
    "measurements-row"
)]
#[case::a_sent_datagram_with_a_sending(
    Measure::Datagrams,
    format!("{datagrams}\n10.000000,sent,1,4,0,64,9.000000\n", datagrams = datagrams_header()),
    "measurements-row"
)]
#[case::a_second_without_its_bytes(
    Measure::Stream,
    format!("{stream}\n2.000000,received,4,1,,\n", stream = stream_header()),
    "measurements-row"
)]
#[case::a_closing_without_its_reason(
    Measure::Stream,
    format!("{stream}\n2.000000,closed,4,1,,\n", stream = stream_header()),
    "measurements-row"
)]
#[case::a_closing_for_an_unknown_reason(
    Measure::Stream,
    format!("{stream}\n2.000000,closed,4,1,,tired\n", stream = stream_header()),
    "measurements-row"
)]
#[case::a_first_byte_without_the_handshake(
    Measure::Sessions,
    format!(
        "{sessions}\n1.000000,1,4,0,completed,0.000000,0.010000,,0.020000,0.030000,5,1448\n",
        sessions = sessions_header()
    ),
    "measurements-row"
)]
#[case::completed_without_its_last_steps(
    Measure::Sessions,
    format!(
        "{sessions}\n1.000000,1,4,0,completed,0.000000,0.010000,,,,0,1448\n",
        sessions = sessions_header()
    ),
    "measurements-row"
)]
#[case::an_unknown_outcome(
    Measure::Sessions,
    format!("{sessions}\n1.000000,1,4,0,done,0.000000,,,,,0,\n", sessions = sessions_header()),
    "measurements-row"
)]
fn a_file_that_is_not_what_its_flow_writes_is_refused_at_its_row(
    #[case] measure: Measure,
    #[case] text: String,
    #[case] refusal: &str,
) {
    let dir = tempfile::tempdir().expect("a directory");
    let name = flow_name("f");
    fs::write(dir.path().join("f.csv"), &text).expect("written");
    let refused = read(dir.path(), &name, measure);
    assert_eq!(
        refused.as_ref().map_err(ReadError::kind).err(),
        Some(refusal),
        "{refused:?}"
    );
    if let Err(ReadError::Row { row, .. }) = refused {
        assert_eq!(row, 0, "the row after the header");
    }
}

#[test]
fn a_flows_file_that_is_not_there_is_unreadable() {
    let dir = tempfile::tempdir().expect("a directory");
    let missing = read(dir.path(), &flow_name("f"), Measure::Datagrams);
    assert_eq!(
        missing.as_ref().map_err(ReadError::kind).err(),
        Some("measurements-unreadable"),
        "{missing:?}"
    );
}
