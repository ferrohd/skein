// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the memory's sampling, on a paused clock with fake accounts, and of its start.

use std::fs;

use skein_common::testing::{node_id, secs};
use skein_sim_model::scenario::Scenario;
use skein_sim_model::testing::static_node;

use super::*;
use crate::testbed::csv::Message;
use crate::testbed::fakes::{Transcript, logged, paused_runtime};

/// A read of the fakes: a node's container's, or simhost's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Read {
    Container(NodeId),
    Host,
}

/// Fake accounts: node N's container is charged N MiB, N MiB at its peak, and N KiB of each kind;
/// simhost has 12 GiB, 8 of them available.
#[derive(Debug, Clone)]
struct FakeAccounts {
    /// How long each read takes.
    takes: Duration,
    start: Instant,
    /// The node whose container does not run from when until when, from t = 0.
    off: Option<(NodeId, Duration, Duration)>,
    /// What fails to be read.
    failing: Option<Read>,
    /// Every read, in order.
    reads: Transcript<Read>,
}

impl FakeAccounts {
    fn new(start: Instant) -> Self {
        Self {
            takes: Duration::from_millis(100),
            start,
            off: None,
            failing: None,
            reads: Transcript::default(),
        }
    }

    /// Waits as long as a read takes; then whether it fails.
    async fn read(&self, read: Read) -> Result<(), AccountError> {
        self.reads.record(read);
        tokio::time::sleep(self.takes).await;
        if self.failing == Some(read) {
            return Err(AccountError::Read {
                path: PathBuf::from("/sys/fs/cgroup/machine.slice"),
                source: io::Error::other("down"),
            });
        }
        Ok(())
    }
}

/// Node `n`'s container, as the fakes charge it.
fn charged(n: NodeId) -> ContainerMemory {
    let mib = u64::from(n.get()) << 20;
    let kib = u64::from(n.get()) << 10;
    ContainerMemory {
        current: Bytes::new(mib),
        peak: Bytes::new(mib),
        anon: Bytes::new(kib),
        file: Bytes::new(kib),
        shmem: Bytes::new(kib),
        kernel: Bytes::new(kib),
    }
}

/// simhost, as the fakes give it.
const HOST: HostMemory = HostMemory {
    total: Bytes::new(12 << 30),
    available: Bytes::new(8 << 30),
};

impl Accounts for FakeAccounts {
    async fn container(&self, node: NodeId) -> Result<Option<ContainerMemory>, AccountError> {
        self.read(Read::Container(node)).await?;
        let now = Instant::now().saturating_duration_since(self.start);
        let runs = self
            .off
            .is_none_or(|(off, from, until)| off != node || now < from || now >= until);
        Ok(runs.then(|| charged(node)))
    }

    async fn host(&self) -> Result<HostMemory, AccountError> {
        self.read(Read::Host).await?;
        Ok(HOST)
    }
}

/// What a watch handed the writer, each row with its read and its time, and the flushes.
#[derive(Debug, Default)]
struct Watched {
    rows: Vec<(Read, Duration)>,
    flushes: usize,
}

/// Watches `nodes` with `accounts` for `time` from the accounts' start, the run's t = 0, which is
/// now. Each container's row must hold what its fake is charged, and simhost's what the fake has.
async fn watch_for(
    nodes: &[NodeId],
    accounts: &FakeAccounts,
    time: Duration,
) -> (Watched, Option<RecorderError<MemoryError>>) {
    let (rows, mut receiver) = Rows::channel();
    let collected = tokio::spawn(async move {
        let mut watched = Watched::default();
        while let Some(message) = receiver.recv().await {
            match message {
                Message::Row(MemoryRow::Container { t, node, memory }) => {
                    assert_eq!(memory, charged(node), "node {node}'s row");
                    watched.rows.push((Read::Container(node), t));
                }
                Message::Row(MemoryRow::Host { t, memory }) => {
                    assert_eq!(memory, HOST, "simhost's row");
                    watched.rows.push((Read::Host, t));
                }
                Message::Flush => watched.flushes = watched.flushes.saturating_add(1),
            }
        }
        watched
    });
    let ended = tokio::select! {
        error = watch(nodes, accounts, &rows, accounts.start) => Some(error),
        () = tokio::time::sleep(time) => None,
    };
    drop(rows);
    (collected.await.expect("collected"), ended)
}

#[tokio::test(start_paused = true)]
async fn every_container_then_simhost_is_read_at_t_0_and_each_second_each_row_at_its_reads_time() {
    let accounts = FakeAccounts::new(Instant::now());
    let (watched, ended) = watch_for(&[node_id(1), node_id(4)], &accounts, secs(2.5)).await;
    assert!(ended.is_none(), "{ended:?}");
    assert_eq!(
        watched.flushes, 3,
        "after each of the samples at 0, 1 and 2 s"
    );
    let mut expected = Vec::new();
    for second in [0.0, 1.0, 2.0] {
        // Each read takes 0.1 s: node 1's container, node 4's, then simhost.
        expected.extend([
            (Read::Container(node_id(1)), secs(second + 0.1)),
            (Read::Container(node_id(4)), secs(second + 0.2)),
            (Read::Host, secs(second + 0.3)),
        ]);
    }
    assert_eq!(watched.rows, expected);
}

#[tokio::test(start_paused = true)]
async fn a_container_that_does_not_run_gives_no_row_and_gives_rows_again_once_it_runs() {
    let accounts = FakeAccounts {
        off: Some((node_id(4), secs(0.95), secs(2.95))),
        ..FakeAccounts::new(Instant::now())
    };
    let (watched, ended) = watch_for(&[node_id(1), node_id(4)], &accounts, secs(3.5)).await;
    assert!(ended.is_none(), "{ended:?}");
    let seconds = |read: Read| -> Vec<u64> {
        watched
            .rows
            .iter()
            .filter(|row| row.0 == read)
            .map(|row| row.1.as_secs())
            .collect()
    };
    assert_eq!(
        seconds(Read::Container(node_id(4))),
        [0, 3],
        "off from 0.95 s to 2.95 s: nothing at 1 or 2 s"
    );
    assert_eq!(seconds(Read::Container(node_id(1))), [0, 1, 2, 3]);
    assert_eq!(seconds(Read::Host), [0, 1, 2, 3]);
}

#[test]
fn a_read_that_fails_is_skipped_the_others_go_on_and_it_is_logged_by_kind_when_the_memory_stops() {
    let mut watched = None;
    let logs = logged(|| {
        paused_runtime().block_on(async {
            let accounts = FakeAccounts {
                failing: Some(Read::Container(node_id(1))),
                ..FakeAccounts::new(Instant::now())
            };
            watched = Some(watch_for(&[node_id(1), node_id(4)], &accounts, secs(1.5)).await);
        });
    });
    let Some((watched, ended)) = watched else {
        panic!("watched");
    };
    assert!(
        ended.is_none(),
        "a failed read does not end the run: {ended:?}"
    );
    let reads: Vec<Read> = watched.rows.iter().map(|row| row.0).collect();
    assert_eq!(
        reads,
        [
            Read::Container(node_id(4)),
            Read::Host,
            Read::Container(node_id(4)),
            Read::Host
        ]
    );
    assert!(
        logs.contains("memory reads failed in the last minute")
            && logs.contains("kind=memory-read count=2"),
        "{logs}"
    );
}

#[tokio::test(start_paused = true)]
async fn simhosts_read_that_fails_is_skipped_and_the_containers_go_on() {
    let accounts = FakeAccounts {
        failing: Some(Read::Host),
        ..FakeAccounts::new(Instant::now())
    };
    let (watched, ended) = watch_for(&[node_id(1)], &accounts, secs(0.5)).await;
    assert!(ended.is_none(), "{ended:?}");
    assert_eq!(watched.rows, [(Read::Container(node_id(1)), secs(0.1))]);
    assert_eq!(
        accounts.reads.calls(),
        [Read::Container(node_id(1)), Read::Host],
        "simhost was asked"
    );
}

#[test]
fn failures_are_counted_by_kind_and_cleared_each_minute() {
    let mut failures = Failures::new(FAILURES_LOGGED_EVERY);
    let read = || AccountError::Read {
        path: PathBuf::from("/proc/meminfo"),
        source: io::Error::other("down"),
    };
    let parse = || AccountError::Parse {
        path: PathBuf::from("/proc/meminfo"),
        source: MemoryFileError::Missing("MemTotal"),
    };
    failures.extend([read(), parse(), read()]);
    for _ in 1..FAILURES_LOGGED_EVERY {
        failures.tick();
    }
    assert_eq!(failures.counts(), [("memory-parse", 1), ("memory-read", 2)]);
    failures.tick();
    assert!(
        failures.counts().is_empty() && failures.ticks() == 0,
        "{failures:?}"
    );
}

/// A run's directory under `tmp`, of a scenario of one node.
fn run_dir(tmp: &std::path::Path) -> RunDir {
    let text = format!(
        "name = \"test\"\nduration_s = 60\nseed = 3\n{}",
        static_node(1, 0.0)
    );
    let scenario = Scenario::from_text(&text).unwrap_or_else(|e| panic!("{e}"));
    RunDir::create(tmp.join("run"), &scenario, scenario.default_run()).expect("made")
}

#[tokio::test]
async fn the_memory_refuses_to_start_if_a_nodes_container_has_no_cgroup_and_makes_no_file() {
    let tmp = tempfile::tempdir().expect("a directory");
    let dir = run_dir(tmp.path());
    let slice = tmp.path().join("machine.slice");
    fs::create_dir_all(&slice).expect("the slice");
    let memory = ThreadedMemory::new(
        vec![node_id(1)],
        dir.clone(),
        Cgroups::new(&slice, &tmp.path().join("meminfo")),
    );
    let refused = memory.spawn(Instant::now(), &Entrances::of(&[]));
    assert!(
        matches!(
            &refused,
            Err(RecorderError::Work(MemoryError::NoCgroup { node, .. })) if *node == node_id(1)
        ),
        "{refused:?}"
    );
    assert_eq!(
        fs::read_dir(dir.metrics()).expect("metrics/").count(),
        0,
        "no file made"
    );
}

#[test]
fn each_kind_of_failure_has_its_label_as_its_text_form() {
    skein_common::testing::assert_text_forms::<AccountErrorKind>(&[
        "memory-read",
        "memory-parse",
        "memory-task",
    ]);
    skein_common::testing::assert_text_forms::<MemoryErrorKind>(&[
        "memory-no-cgroup",
        "memory-unreadable",
    ]);
}
