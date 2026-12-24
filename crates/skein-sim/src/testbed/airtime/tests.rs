// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the airtime's loop on a paused clock, fed through a socket pair.

use skein_common::identity::MacRole;
use tokio::net::UnixDatagram;
use tokio::sync::mpsc;

use super::frame::Category;
use super::rows::AirtimeRow;
use super::testing::{BEACON, QOS_DATA, RecordBytes, broadcast, frame};
use super::*;
use crate::testbed::csv::Message;

fn node(n: u8) -> NodeId {
    NodeId::new(n).expect("a node ID")
}

/// The run's t = 0 on `CLOCK_MONOTONIC`.
const ZERO: Duration = Duration::from_secs(1000);

/// `ms` from t = 0 on `CLOCK_MONOTONIC` (ns).
fn at(ms: u64) -> u64 {
    u64::try_from(ZERO.saturating_add(Duration::from_millis(ms)).as_nanos()).expect("ns")
}

/// A 200-byte beacon of node `n` at `ms` from t = 0, with wmediumd's TXTIME `txtime` µs.
fn beacon(n: u8, ms: u64, txtime: u32) -> Vec<u8> {
    let me = node(n).mac(MacRole::Mesh5);
    RecordBytes {
        attempts: vec![(0, 1, 0, txtime)],
        ..RecordBytes::new(me, at(ms), frame(BEACON, broadcast(), me, &[0; 12]), 200)
    }
    .bytes()
}

/// What the loop wrote: each airtime row as (second, node, frames), each channel row as (second,
/// band, frames, missed), and how often it had them written out.
#[derive(Debug, Default)]
struct Written {
    airtime: Vec<(u64, Option<NodeId>, u64)>,
    channels: Vec<(u64, Band, u64, u64)>,
    flushes: usize,
}

fn written(mut receiver: mpsc::Receiver<Message<AirtimeRow>>) -> Written {
    let mut written = Written::default();
    while let Ok(message) = receiver.try_recv() {
        match message {
            Message::Row(
                _,
                AirtimeRow::Airtime {
                    second,
                    node,
                    totals,
                    ..
                },
            ) => written.airtime.push((second, node, totals.frames)),
            Message::Row(
                _,
                AirtimeRow::Channel {
                    second,
                    band,
                    channel,
                },
            ) => written
                .channels
                .push((second, band, channel.frames, channel.missed)),
            Message::Flush => written.flushes = written.flushes.saturating_add(1),
        }
    }
    written
}

/// Runs the loop on `datagrams`, sent before it starts, for `run` of the run, then stops it.
async fn watched(datagrams: &[Vec<u8>], run: Duration) -> Written {
    let (wmediumd, skein_sim) = UnixDatagram::pair().expect("a socket pair");
    for datagram in datagrams {
        wmediumd.send(datagram).await.expect("sent");
    }
    let (rows, receiver) = Rows::channel();
    let (tell, stop) = Stop::channel();
    let clock = Clock {
        start: Instant::now(),
        zero: ZERO,
    };
    let basic = BasicRatesOf::new();
    let watching = watch(&skein_sim, &basic, &rows, clock, stop);
    let stopping = async {
        tokio::time::sleep(run).await;
        tell.send(()).expect("told");
    };
    let (watched, ()) = tokio::join!(watching, stopping);
    watched.expect("watched");
    drop(rows);
    written(receiver)
}

#[tokio::test(start_paused = true)]
async fn each_second_is_written_two_seconds_after_it_ends_and_the_rest_when_stopped() {
    let written = watched(
        &[
            beacon(1, 100, 40),
            beacon(4, 900, 40),
            beacon(1, 1100, 40),
            beacon(1, 3500, 40),
        ],
        Duration::from_millis(4500),
    )
    .await;
    // By 4.5 s, seconds 0 and 1 are ready (at 3 and 4 s); the stop writes 2 and 3.
    assert_eq!(
        written.airtime,
        [
            (0, Some(node(1)), 1),
            (0, Some(node(4)), 1),
            (1, Some(node(1)), 1),
            (3, Some(node(1)), 1),
        ]
    );
    let mesh5: Vec<(u64, u64)> = written
        .channels
        .iter()
        .filter(|row| row.1 == Band::Mesh5)
        .map(|row| (row.0, row.2))
        .collect();
    assert_eq!(mesh5, [(0, 2), (1, 1), (2, 0), (3, 1)]);
    assert_eq!(written.channels.len(), 8, "both bands each second");
    assert_eq!(written.flushes, 3, "at 3 s, at 4 s, and when stopped");
}

#[tokio::test(start_paused = true)]
async fn a_datagram_that_is_no_record_is_left_out_a_frame_cut_short_is_missed_and_the_others_go_on()
{
    let me = node(1).mac(MacRole::Mesh5);
    let cut_short = RecordBytes::new(me, at(150), vec![BEACON, 0], 200).bytes();
    let written = watched(
        &[
            b"no record".to_vec(),
            beacon(1, 100, 40),
            cut_short,
            beacon(1, 200, 999),
        ],
        Duration::from_millis(500),
    )
    .await;
    // The TXTIME mismatch is logged, its frame counted.
    assert_eq!(written.airtime, [(0, Some(node(1)), 2)]);
    assert_eq!(
        written.channels,
        [(0, Band::Mesh24, 0, 0), (0, Band::Mesh5, 2, 1)]
    );
}

/// An acknowledged 100-byte data frame from node `n`'s `mesh5` to node 4 at 54 Mb/s, with
/// wmediumd's TXTIME: 20 + 4 ⌈(16 + 800 + 6) / 216⌉ = 36 µs.
fn data_at_54(n: u8) -> Vec<u8> {
    let me = node(n).mac(MacRole::Mesh5);
    RecordBytes {
        attempts: vec![(7, 1, 0, 36)],
        ..RecordBytes::new(
            me,
            at(100),
            frame(QOS_DATA, node(4).mac(MacRole::Mesh5), me, &[0; 8]),
            100,
        )
    }
    .bytes()
}

#[test]
fn an_ack_goes_at_its_transmitters_basic_rates_on_its_band_else_at_the_mandatory_ones() {
    let basic = basic_rates([
        (node(1), Band::Mesh5, &[6][..]),
        (node(1), Band::Mesh24, &[12][..]),
    ])
    .expect("read");
    let mut seconds = Seconds::new(ZERO);
    let mut problems = Problems::default();
    for n in [1, 2] {
        account(&data_at_54(n), &basic, &mut seconds, &mut problems);
    }
    assert!(problems.by_kind.is_empty(), "{:?}", problems.by_kind);
    let rest = seconds.rest();
    let [(0, second)] = rest.as_slice() else {
        panic!("second 0 alone: {rest:?}");
    };
    // The frame with its FCS, 20 + 4 ⌈(16 + 832 + 6) / 216⌉ = 36, SIFS 16, and the ACK: node 1's
    // at 6 Mb/s, mesh5's one basic rate, 20 + 4 ⌈134 / 24⌉ = 44; node 2, unknown here, at
    // 24 Mb/s, the highest mandatory rate at or below 54: 20 + 4 ⌈134 / 96⌉ = 28.
    for (n, micros) in [(1, 96), (2, 80)] {
        let totals = second.airtime[&(Band::Mesh5, Some(node(n)), Category::UnicastData)];
        assert_eq!(totals.time, Duration::from_micros(micros), "node {n}");
    }
}

#[test]
fn problems_are_counted_by_kind_and_cleared_when_logged() {
    let mut problems = Problems::default();
    problems.add(Problem::Record(RecordError::Magic));
    problems.add(Problem::Record(RecordError::Magic));
    problems.add(Problem::Frame(ShortFrame(3)));
    let counts: Vec<(&str, u64)> = problems
        .by_kind
        .iter()
        .map(|(kind, (count, _))| (*kind, *count))
        .collect();
    assert_eq!(counts, [("frame-short", 1), ("record-magic", 2)]);
    for _ in 1..PROBLEMS_LOGGED_EVERY {
        problems.tick();
    }
    assert_eq!(problems.by_kind.len(), 2);
    problems.tick();
    assert!(problems.by_kind.is_empty() && problems.periods == 0);
}

#[test]
fn each_nodes_basic_rates_are_read_and_one_that_is_no_legacy_rate_is_refused() {
    let read = basic_rates([
        (node(1), Band::Mesh24, &[6, 12, 24][..]),
        (node(1), Band::Mesh5, &[6][..]),
    ])
    .expect("read");
    assert_eq!(read.keys().count(), 2);
    let refused = basic_rates([(node(1), Band::Mesh24, &[6, 7][..])]).expect_err("refused");
    assert_eq!(refused.kind(), "basic-rate-unknown");
}
