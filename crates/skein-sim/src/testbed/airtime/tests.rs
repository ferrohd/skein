// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the airtime's loop on a paused clock, fed through a socket pair.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use proptest::prelude::*;
use skein_common::identity::{MacAddress, MacRole};
use skein_common::testing::node_id;
use tokio::net::UnixDatagram;
use tokio::sync::mpsc;

use super::ccmp::{KeyId, TemporalKey};
use super::frame::Category;
use super::keys::InstalledKey;
use super::record::MAX_PREFIX;
use super::recorded;
use super::rows::AirtimeRow;
use super::testing::{
    BEACON, FakeKeys, NoKeys, QOS_DATA, RecordBytes, broadcast, frame, mutated, recorded_frames,
    recorded_keys,
};
use super::*;
use crate::testbed::csv::Message;
use crate::testbed::plan::Radio;

/// The run's t = 0 on `CLOCK_MONOTONIC`.
const ZERO: Duration = Duration::from_secs(1000);
/// When the run stops in the tests that account records without the loop: after their frames,
/// all in second 0.
const STOPPED: Duration = Duration::from_secs(1);

/// `ms` from t = 0 on `CLOCK_MONOTONIC` (ns).
fn at(ms: u64) -> u64 {
    u64::try_from(ZERO.saturating_add(Duration::from_millis(ms)).as_nanos()).expect("ns")
}

/// A 200-byte beacon of node `n` at `ms` from t = 0, with wmediumd's TXTIME `txtime` µs.
fn beacon(n: u8, ms: u64, txtime: u32) -> Vec<u8> {
    let me = node_id(n).mac(MacRole::Mesh5);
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
            Message::Row(AirtimeRow::Airtime {
                second,
                node,
                totals,
                ..
            }) => written.airtime.push((second, node, totals.frames)),
            Message::Row(AirtimeRow::Channel {
                second,
                band,
                channel,
            }) => written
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
    let stop = CancellationToken::new();
    let tell = stop.clone();
    let clock = Clock {
        start: Instant::now(),
        zero: ZERO,
    };
    let basic = BasicRatesOf::new();
    let watching = watch(&skein_sim, &basic, &NoKeys, &rows, clock, stop);
    let stopping = async {
        tokio::time::sleep(run).await;
        tell.cancel();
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
            (0, Some(node_id(1)), 1),
            (0, Some(node_id(4)), 1),
            (1, Some(node_id(1)), 1),
            (3, Some(node_id(1)), 1),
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

/// A year (365 days) (ms).
const A_YEAR_MS: u64 = 365 * 24 * 60 * 60 * 1000;

#[tokio::test(start_paused = true)]
async fn a_record_a_year_ahead_ends_the_run_at_once_with_its_own_seconds_and_counts_as_missed() {
    let written = watched(
        &[
            beacon(1, 100, 40),
            beacon(4, A_YEAR_MS, 40),
            beacon(1, 3500, 40),
        ],
        Duration::from_millis(4500),
    )
    .await;
    // The seconds of the same run without it: 0 and 1 at 3 and 4 s, 2 and 3 when stopped. It is
    // missed in second 2, the first the stop writes.
    assert_eq!(
        written.airtime,
        [(0, Some(node_id(1)), 1), (3, Some(node_id(1)), 1)]
    );
    let mesh5: Vec<(u64, u64, u64)> = written
        .channels
        .iter()
        .filter(|row| row.1 == Band::Mesh5)
        .map(|&(second, _, frames, missed)| (second, frames, missed))
        .collect();
    assert_eq!(mesh5, [(0, 1, 0), (1, 0, 0), (2, 0, 1), (3, 1, 0)]);
    assert_eq!(written.channels.len(), 8, "both bands each second");
    assert_eq!(written.flushes, 3, "at 3 s, at 4 s, and when stopped");
}

/// How far the clock moves each time wmediumd has filled the socket.
const FLOOD_STEP: Duration = Duration::from_millis(10);

#[tokio::test(start_paused = true)]
async fn a_second_is_written_two_seconds_after_it_ends_while_records_keep_coming() {
    let (wmediumd, skein_sim) = std::os::unix::net::UnixDatagram::pair().expect("a socket pair");
    for end in [&wmediumd, &skein_sim] {
        end.set_nonblocking(true).expect("non-blocking");
    }
    let skein_sim = UnixDatagram::from_std(skein_sim).expect("registered");
    let (rows, mut receiver) = Rows::channel();
    let stop = CancellationToken::new();
    let tell = stop.clone();
    let start = Instant::now();
    let flooding = tokio::spawn(async move {
        let record = beacon(1, 100, 40);
        let mut written = None;
        while written.is_none() && start.elapsed() < Duration::from_secs(5) {
            // As many records as the socket takes, more than the loop reads before tokio's task
            // budget has it yield: whenever it reads, a record is waiting.
            while wmediumd.send(&record).is_ok() {}
            tokio::time::advance(FLOOD_STEP).await;
            while let Ok(message) = receiver.try_recv() {
                if let Message::Row(AirtimeRow::Channel { second: 0, .. }) = message {
                    written.get_or_insert(start.elapsed());
                }
            }
        }
        tell.cancel();
        // The rows written when stopped still have their reader.
        (written, receiver)
    });
    let clock = Clock { start, zero: ZERO };
    let basic = BasicRatesOf::new();
    watch(&skein_sim, &basic, &NoKeys, &rows, clock, stop)
        .await
        .expect("watched");
    let (written, _receiver) = flooding.await.expect("flooded");
    // Second 0 ends at 1 s, and is written 2 s later (ADR-112 item 6).
    let due = Duration::from_secs(3);
    assert!(
        written.is_some_and(|at| (due..=due + FLOOD_STEP).contains(&at)),
        "second 0 written at {written:?}"
    );
}

/// wmediumd's end of the socket (patch 0006): unbound, each record sent to the socket's path
/// without waiting.
fn wmediumd() -> std::os::unix::net::UnixDatagram {
    let wmediumd = std::os::unix::net::UnixDatagram::unbound().expect("a socket");
    wmediumd.set_nonblocking(true).expect("non-blocking");
    wmediumd
}

#[test]
fn a_socket_shut_for_reading_refuses_new_records_and_keeps_those_it_holds() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("frames.sock");
    let skein_sim = bind(&path).expect("bound");
    let wmediumd = wmediumd();
    let record = beacon(1, 100, 40);
    for n in 1..=3 {
        wmediumd
            .send_to(&record, &path)
            .unwrap_or_else(|e| panic!("record {n}: {e}"));
    }
    skein_sim
        .shutdown(std::net::Shutdown::Read)
        .expect("shut for reading");
    // No reader, not a full queue: patch 0006 counts it as no record lost, and forgets those it
    // counted (#362).
    let refused = wmediumd.send_to(&record, &path).expect_err("refused");
    assert_eq!(refused.kind(), io::ErrorKind::BrokenPipe, "{refused}");
    let mut buffer = vec![0; DATAGRAM];
    for n in 1..=3 {
        let length = skein_sim
            .recv(&mut buffer)
            .unwrap_or_else(|e| panic!("record {n}: {e}"));
        assert_eq!(buffer[..length], record, "record {n}");
    }
    let empty = skein_sim.recv(&mut buffer).expect_err("nothing left");
    assert_eq!(empty.kind(), io::ErrorKind::WouldBlock, "{empty}");
}

/// When the run flooded from its stop on stops: after the ticks that write seconds 0 and 1.
const FLOODED_AT: Duration = Duration::from_millis(4500);
/// The most records wmediumd's stand-in sends: more than a socket's queue holds
/// (`net.unix.max_dgram_qlen`, 16384 on simhost, ADR-112 item 2), so a drain that reads them as
/// they come still ends, and fails the test instead of hanging it.
const FLOOD_CAP: u64 = 100_000;

/// Why wmediumd's stand-in stopped sending.
#[derive(Debug)]
enum Flooded {
    /// A send failed, other than on a full queue.
    Refused(io::Error),
    /// The queue was still full after the loop had ended.
    Full,
    /// It sent [`FLOOD_CAP`] records.
    Capped,
}

/// Fills the queue of the socket at `path` with `record` from `wmediumd`: how many it took.
fn fill(wmediumd: &std::os::unix::net::UnixDatagram, path: &Path, record: &[u8]) -> u64 {
    let mut queued = 0_u64;
    loop {
        match wmediumd.send_to(record, path) {
            Ok(_) => queued = queued.saturating_add(1),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return queued,
            Err(e) => panic!("after {queued} records: {e}"),
        }
    }
}

/// Sends `record` to `path` from `wmediumd` until a send fails other than on a full queue, as
/// wmediumd sends until teardown; `ended` says the loop has ended. The records sent, and why it
/// stopped.
fn flood(
    wmediumd: &std::os::unix::net::UnixDatagram,
    path: &Path,
    record: &[u8],
    ended: &AtomicBool,
) -> (u64, Flooded) {
    let mut sent = 0_u64;
    loop {
        // Read before the send: a queue full after the loop's end is then no stop's.
        let after_the_loop = ended.load(Ordering::Acquire);
        match wmediumd.send_to(record, path) {
            Ok(_) => {
                sent = sent.saturating_add(1);
                if sent == FLOOD_CAP {
                    return (sent, Flooded::Capped);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if after_the_loop {
                    return (sent, Flooded::Full);
                }
                std::thread::yield_now();
            }
            Err(e) => return (sent, Flooded::Refused(e)),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_stop_ends_while_records_keep_coming_and_accounts_those_queued_at_it() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("frames.sock");
    let skein_sim = UnixDatagram::from_std(bind(&path).expect("bound")).expect("registered");
    let wmediumd = wmediumd();
    let ended = Arc::new(AtomicBool::new(false));
    let (rows, receiver) = Rows::channel();
    let stop = CancellationToken::new();
    let tell = stop.clone();
    let clock = Clock {
        start: Instant::now(),
        zero: ZERO,
    };
    let basic = BasicRatesOf::new();
    let watching = watch(&skein_sim, &basic, &NoKeys, &rows, clock, stop);
    let stopping = async {
        tokio::time::sleep(FLOODED_AT).await;
        tell.cancel();
        // Records only from the stop on: a socket that keeps receiving leaves the runtime never
        // idle, so the paused clock would not get to the stop. The queue is full before the loop
        // sees the stop, and a thread goes on sending.
        let record = beacon(1, 4500, 40);
        let queued = fill(&wmediumd, &path, &record);
        let flooding = wmediumd.try_clone().expect("wmediumd's end again");
        let (path, ended) = (path.clone(), Arc::clone(&ended));
        let thread = std::thread::spawn(move || flood(&flooding, &path, &record, &ended));
        (queued, thread)
    };
    // The loop sees the stop a poll after it is told, once tokio has seen the records come (the
    // next test has the other order).
    let (watched, (queued, flooding)) = tokio::join!(biased; watching, stopping);
    ended.store(true, Ordering::Release);
    watched.expect("watched");
    let (sent, flooded) = flooding.join().expect("flooded");
    drop(rows);
    let written = written(receiver);
    assert!(
        matches!(&flooded, Flooded::Refused(e) if e.kind() == io::ErrorKind::BrokenPipe),
        "{flooded:?} after {sent} more records"
    );
    assert!(queued > 0, "a full queue at the stop");
    let frames = queued.saturating_add(sent);
    assert_eq!(written.airtime, [(4, Some(node_id(1)), frames)]);
    // Seconds 0 and 1 at 3 and 4 s; the stop writes 2 to 4, the last with a frame.
    let channels: Vec<_> = (0..4)
        .flat_map(|second| [(second, Band::Mesh24, 0, 0), (second, Band::Mesh5, 0, 0)])
        .chain([(4, Band::Mesh24, 0, 0), (4, Band::Mesh5, frames, 0)])
        .collect();
    assert_eq!(written.channels, channels, "every band each second");
    assert_eq!(written.flushes, 3, "at 3 s, at 4 s, and when stopped");
}

#[tokio::test(start_paused = true)]
async fn records_queued_at_the_stop_are_accounted_though_tokio_has_not_seen_them_come() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("frames.sock");
    let skein_sim = UnixDatagram::from_std(bind(&path).expect("bound")).expect("registered");
    let wmediumd = wmediumd();
    let (rows, receiver) = Rows::channel();
    let stop = CancellationToken::new();
    let tell = stop.clone();
    let clock = Clock {
        start: Instant::now(),
        zero: ZERO,
    };
    let basic = BasicRatesOf::new();
    let watching = watch(&skein_sim, &basic, &NoKeys, &rows, clock, stop);
    let stopping = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        for ms in [100, 200, 300] {
            wmediumd.send_to(&beacon(1, ms, 40), &path).expect("queued");
        }
        tell.cancel();
    };
    // The loop sees the stop in the poll the records came in: tokio's I/O driver has not run
    // since, so its readiness says the socket is empty.
    let ((), watched) = tokio::join!(biased; stopping, watching);
    watched.expect("watched");
    drop(rows);
    let written = written(receiver);
    assert_eq!(written.airtime, [(0, Some(node_id(1)), 3)]);
    assert_eq!(
        written.channels,
        [(0, Band::Mesh24, 0, 0), (0, Band::Mesh5, 3, 0)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_frames_keys_are_read_before_the_next_record_is_accounted_in_the_loop_and_at_the_stop() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("frames.sock");
    let skein_sim = UnixDatagram::from_std(bind(&path).expect("bound")).expect("registered");
    let wmediumd = wmediumd();
    // Six records of mesh24 come before the loop starts, six of mesh5 at the stop, for the drain: a
    // socket of a new network namespace, as the build's sandbox, queues 10
    // (`net.unix.max_dgram_qlen`).
    let (mut mesh24, mut mesh5): (Vec<_>, Vec<_>) = recorded_records()
        .into_iter()
        .zip(&recorded::FRAMES)
        .partition(|(_, (case, ..))| case.contains("mesh24"));
    mesh24.truncate(6);
    mesh5.truncate(6);
    for (record, _) in &mesh24 {
        wmediumd.send_to(record, &path).expect("queued");
    }
    let keys = recorded_keys();
    let (rows, mut receiver) = Rows::channel();
    let stop = CancellationToken::new();
    let tell = stop.clone();
    let clock = Clock {
        start: Instant::now(),
        zero: ZERO,
    };
    let basic = BasicRatesOf::new();
    let watching = watch(&skein_sim, &basic, &keys, &rows, clock, stop);
    let stopping = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        for (record, _) in &mesh5 {
            wmediumd.send_to(record, &path).expect("queued");
        }
        tell.cancel();
    };
    let ((), watched) = tokio::join!(biased; stopping, watching);
    watched.expect("watched");
    drop(rows);
    // Each radio's keys read once, when its first record came: mesh24's in the loop, then
    // mesh5's in the drain, each in the order of their records.
    assert_eq!(
        keys.reads(),
        [
            Radio::new(node_id(1), Band::Mesh24),
            Radio::new(node_id(4), Band::Mesh24),
            Radio::new(node_id(4), Band::Mesh5),
            Radio::new(node_id(1), Band::Mesh5),
        ]
    );
    let mut counted = BTreeMap::<Category, u64>::new();
    while let Ok(message) = receiver.try_recv() {
        if let Message::Row(AirtimeRow::Airtime {
            category, totals, ..
        }) = message
        {
            let frames = counted.entry(category).or_default();
            *frames = frames.saturating_add(totals.frames);
        }
    }
    let mut expected = BTreeMap::<Category, u64>::new();
    for (_, (_, category, _)) in mesh24.iter().chain(&mesh5) {
        let frames = expected.entry(*category).or_default();
        *frames = frames.saturating_add(1);
    }
    assert_eq!(counted, expected, "every frame in its category");
}

#[tokio::test(start_paused = true)]
async fn a_datagram_that_is_no_record_is_left_out_a_frame_cut_short_is_missed_and_the_others_go_on()
{
    let me = node_id(1).mac(MacRole::Mesh5);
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
    assert_eq!(written.airtime, [(0, Some(node_id(1)), 2)]);
    assert_eq!(
        written.channels,
        [(0, Band::Mesh24, 0, 0), (0, Band::Mesh5, 2, 1)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_frame_cut_short_is_missed_with_the_records_lost_before_it() {
    let me = node_id(1).mac(MacRole::Mesh5);
    let cut_short = RecordBytes {
        lost: 2,
        ..RecordBytes::new(me, at(150), vec![BEACON, 0], 200)
    }
    .bytes();
    let written = watched(&[beacon(1, 100, 40), cut_short], Duration::from_millis(500)).await;
    assert_eq!(
        written.channels,
        [(0, Band::Mesh24, 0, 0), (0, Band::Mesh5, 1, 1 + 2)]
    );
}

/// An acknowledged 100-byte data frame in the clear from node `n`'s `mesh5` to node 4 at 54 Mb/s,
/// with wmediumd's TXTIME: 20 + 4 ⌈(16 + 800 + 6) / 216⌉ = 36 µs. It carries no mesh frame.
fn data_at_54(n: u8) -> Vec<u8> {
    let me = node_id(n).mac(MacRole::Mesh5);
    RecordBytes {
        attempts: vec![(7, 1, 0, 36)],
        ..RecordBytes::new(
            me,
            at(100),
            frame(QOS_DATA, node_id(4).mac(MacRole::Mesh5), me, &[0; 8]),
            100,
        )
    }
    .bytes()
}

#[test]
fn an_ack_goes_at_its_transmitters_basic_rates_on_its_band_else_at_the_mandatory_ones() {
    let basic = basic_rates([
        (node_id(1), Band::Mesh5, &[6][..]),
        (node_id(1), Band::Mesh24, &[12][..]),
    ])
    .expect("read");
    let mut seconds = Seconds::new(ZERO);
    let mut problems = Problems::new(PROBLEMS_LOGGED_EVERY);
    let mut ring = KeyRing::default();
    for n in [1, 2] {
        let mut accounts = Accounts {
            basic: &basic,
            ring: &mut ring,
            seconds: &mut seconds,
            problems: &mut problems,
        };
        let Accounting::Counted = accounts.account(&data_at_54(n), Duration::ZERO) else {
            panic!("a frame in the clear needs no keys");
        };
    }
    assert_eq!(problems.counts(), []);
    let rest = seconds.rest(STOPPED);
    let [(0, second)] = rest.as_slice() else {
        panic!("second 0 alone: {rest:?}");
    };
    // The frame with its FCS, 20 + 4 ⌈(16 + 832 + 6) / 216⌉ = 36, SIFS 16, and the ACK: node 1's
    // at 6 Mb/s, mesh5's one basic rate, 20 + 4 ⌈134 / 24⌉ = 44; node 2, unknown here, at
    // 24 Mb/s, the highest mandatory rate at or below 54: 20 + 4 ⌈134 / 96⌉ = 28.
    for (n, micros) in [(1, 96), (2, 80)] {
        let totals = second.airtime[&(Band::Mesh5, Some(node_id(n)), Category::NonBatman)];
        assert_eq!(totals.time, Duration::from_micros(micros), "node {n}");
    }
}

#[test]
fn problems_are_counted_by_kind_and_cleared_when_logged() {
    let mut problems = Problems::new(PROBLEMS_LOGGED_EVERY);
    problems.add(Problem::Record(RecordError::Magic));
    problems.add(Problem::Record(RecordError::Magic));
    problems.add(Problem::Frame(ShortFrame(3)));
    assert_eq!(problems.counts(), [("frame-short", 1), ("record-magic", 2)]);
    for _ in 1..PROBLEMS_LOGGED_EVERY {
        problems.tick();
    }
    assert_eq!(problems.counts().len(), 2);
    problems.tick();
    assert!(problems.counts().is_empty() && problems.ticks() == 0);
}

#[test]
fn each_nodes_basic_rates_are_read_and_one_that_is_no_legacy_rate_is_refused() {
    let read = basic_rates([
        (node_id(1), Band::Mesh24, &[6, 12, 24][..]),
        (node_id(1), Band::Mesh5, &[6][..]),
    ])
    .expect("read");
    assert_eq!(read.keys().count(), 2);
    let refused = basic_rates([(node_id(1), Band::Mesh24, &[6, 7][..])]).expect_err("refused");
    assert_eq!(refused.kind(), "basic-rate-unknown");
}

/// The record of node 1's recorded ELP on `mesh24` (`recorded`), at `at_ms`, as wmediumd sends it:
/// 76 bytes at 24 Mb/s, 20 + 4 ⌈(16 + 608 + 6) / 96⌉ + 6 = 54 µs.
fn recorded_elp(at_ms: u64) -> Vec<u8> {
    let (_, _, elp) = recorded::FRAMES
        .iter()
        .find(|(case, ..)| case.starts_with("ELP, mesh24"))
        .expect("the ELP");
    let prefix = hex::decode(elp).expect("hex");
    let length = u16::try_from(prefix.len()).expect("a short frame");
    RecordBytes {
        freq: 2462,
        flags: 0,
        attempts: vec![(8, 1, 0, 54)],
        ..RecordBytes::new(node_id(1).mac(MacRole::Mesh24), at(at_ms), prefix, length)
    }
    .bytes()
}

#[test]
fn a_data_frame_no_key_opens_or_cut_short_counts_undecrypted_and_its_problem_is_kept() {
    let basic = BasicRatesOf::new();
    let mut seconds = Seconds::new(ZERO);
    let mut problems = Problems::new(PROBLEMS_LOGGED_EVERY);
    let keys = FakeKeys::default();
    let mut ring = KeyRing::default();
    let radio = Radio::new(node_id(1), Band::Mesh24);
    // Node 1's group key, ID 1, as recorded.
    let group_key = recorded::KEYS
        .iter()
        .find(|(n, band, id, peer, _)| {
            *n == 1 && *band == Band::Mesh24 && *id == 1 && peer.is_none()
        })
        .map(|&(_, _, _, _, key)| InstalledKey {
            id: KeyId::new(1).expect("an ID"),
            peer: None,
            key: TemporalKey::from_hex(key).expect("a key"),
        })
        .expect("node 1's group key");
    let me = node_id(1).mac(MacRole::Mesh24);
    // 100 bytes at 24 Mb/s: 20 + 4 ⌈(16 + 800 + 6) / 96⌉ + 6 = 62 µs.
    let cut_short = RecordBytes {
        freq: 2462,
        attempts: vec![(8, 1, 0, 62)],
        ..RecordBytes::new(
            me,
            at(400),
            vec![
                QOS_DATA, 0x42, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1, 2,
            ],
            100,
        )
    }
    .bytes();
    for (datagram, now_ms) in [
        // Before the keys: none opens it.
        (recorded_elp(100), 100),
        (cut_short, 150),
    ] {
        let mut accounts = Accounts {
            basic: &basic,
            ring: &mut ring,
            seconds: &mut seconds,
            problems: &mut problems,
        };
        keys.account(&mut accounts, &datagram, Duration::from_millis(now_ms));
    }
    keys.set(radio, vec![group_key]);
    let mut accounts = Accounts {
        basic: &basic,
        ring: &mut ring,
        seconds: &mut seconds,
        problems: &mut problems,
    };
    // Read again past 100 ms: it opens.
    keys.account(
        &mut accounts,
        &recorded_elp(500),
        Duration::from_millis(500),
    );
    assert_eq!(problems.counts(), [("data-short", 1), ("key-missing", 1)]);
    let rest = seconds.rest(STOPPED);
    let [(0, second)] = rest.as_slice() else {
        panic!("{rest:?}");
    };
    let frames: Vec<(Category, u64)> = second
        .airtime
        .iter()
        .map(|((_, _, category), totals)| (*category, totals.frames))
        .collect();
    assert_eq!(frames, [(Category::Elp, 1), (Category::Undecrypted, 2)]);
}

#[tokio::test]
async fn a_datagram_longer_than_the_longest_record_is_cut_by_the_buffer_and_refused_for_its_length()
{
    let me = node_id(1).mac(MacRole::Mesh5);
    let longest = RecordBytes {
        attempts: vec![(0, 1, 0, 44); 4],
        prefix: vec![0; MAX_PREFIX],
        ..RecordBytes::new(me, at(100), Vec::new(), 1500)
    }
    .bytes();
    let longer = [&longest[..], &[0; 100]].concat();
    let (wmediumd, skein_sim) = UnixDatagram::pair().expect("a socket pair");
    for datagram in [&longest, &longer] {
        wmediumd.send(datagram).await.expect("sent");
    }
    let mut buffer = vec![0; DATAGRAM];
    let length = skein_sim.recv(&mut buffer).await.expect("received");
    assert_eq!(length, MAX_RECORD, "the longest record, whole");
    Transmission::parse(&buffer[..length]).expect("a record");
    let length = skein_sim.recv(&mut buffer).await.expect("received");
    assert_eq!(length, DATAGRAM, "cut to the buffer");
    let refused = Transmission::parse(&buffer[..length]).expect_err("cut");
    assert_eq!(refused.kind(), "record-length");
}

/// A record wmediumd would send of each recorded frame, at 100 ms, at the rate its band's records
/// carry: 24 Mb/s on 2.4 GHz, then HT MCS 7; 6 Mb/s on 5 GHz.
fn recorded_records() -> Vec<Vec<u8>> {
    recorded_frames()
        .into_iter()
        .map(|prefix| {
            let transmitter = MacAddress::new(prefix[10..16].try_into().expect("an address"));
            let length = u16::try_from(prefix.len()).expect("a short frame");
            let mesh24 = transmitter.decode().map(|(_, role)| role) == Some(MacRole::Mesh24);
            let (freq, attempts) = if mesh24 {
                (2462, vec![(8, 1, 0, 0), (7, 2, 1 << 3, 0)])
            } else {
                (5180, vec![(0, 1, 0, 0)])
            };
            RecordBytes {
                freq,
                attempts,
                ..RecordBytes::new(transmitter, at(100), prefix, length)
            }
            .bytes()
        })
        .collect()
}

/// Accounts `datagram` as the loop does, with the recorded keys.
fn account(datagram: &[u8]) -> (Problems, Seconds) {
    let basic = BasicRatesOf::new();
    let mut seconds = Seconds::new(ZERO);
    let mut problems = Problems::new(PROBLEMS_LOGGED_EVERY);
    let keys = recorded_keys();
    let mut ring = KeyRing::default();
    let mut accounts = Accounts {
        basic: &basic,
        ring: &mut ring,
        seconds: &mut seconds,
        problems: &mut problems,
    };
    keys.account(&mut accounts, datagram, Duration::ZERO);
    (problems, seconds)
}

#[test]
fn every_recorded_frames_record_is_accounted_in_its_category_without_a_problem() {
    for (datagram, &(case, category, _)) in recorded_records().iter().zip(&recorded::FRAMES) {
        let (problems, mut seconds) = account(datagram);
        let counts = problems.counts();
        assert!(
            counts.iter().all(|(kind, _)| *kind == "txtime-mismatch"),
            "{case}: {counts:?}"
        );
        let rest = seconds.rest(STOPPED);
        let [(0, second)] = rest.as_slice() else {
            panic!("{case}: {rest:?}");
        };
        let categories: Vec<Category> = second.airtime.keys().map(|&(.., c)| c).collect();
        assert_eq!(categories, [category], "{case}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn a_recorded_frames_record_changed_is_counted_once_as_a_frame_or_a_problem(
        datagram in mutated(recorded_records(), 48 + 2 * 8 + 40),
    ) {
        let (problems, seconds) = account(&datagram);
        let counted = seconds.counted();
        let kinds: Vec<&str> = problems.counts().iter().map(|&(kind, _)| kind).collect();
        let Ok(transmission) = Transmission::parse(&datagram) else {
            prop_assert_eq!(counted, (0, 0), "a datagram that is no record: {:?}", kinds);
            return Ok(());
        };
        let lost = u64::from(transmission.lost().records);
        if frame::classify(transmission.prefix()).is_err() {
            prop_assert_eq!(counted, (0, lost.saturating_add(1)), "a frame cut short");
            prop_assert_eq!(kinds, ["frame-short"]);
        } else if transmission.start() < ZERO {
            prop_assert_eq!(counted, (0, 0), "a frame before the run");
        } else {
            prop_assert_eq!(counted, (1, lost), "a frame: {:?}", kinds);
        }
    }
}
