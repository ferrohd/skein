// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of recorders, together and on their threads.

use std::path::PathBuf;
use std::pin::pin;
use std::task::Poll;
use std::time::Duration;

use rstest::rstest;
use serde::Deserialize;
use skein_common::testing::node_id;
use skein_sim_model::testing::flow_name;
use tokio::sync::{oneshot, watch};

use super::*;
use crate::testbed::airtime::AirtimeError;
use crate::testbed::csv::{self, FileSpec};
use crate::testbed::fakes::{self, Transcript, one_blocking_thread_held};
use crate::testbed::memory::{AccountError, MemoryError, MemoryFileError};
use crate::testbed::metrics::{MetricsError, OpenError};
use crate::testbed::plan::Netns;
use crate::testbed::ports::NotHeld;
use crate::testbed::traffic::{SocketError, TrafficError};
use skein_netlink::NetlinkError;

/// What a test recorder did, in order, by name.
type Log = Transcript<String>;

fn failure() -> PlayError {
    PlayError::Traffic(RecorderError::WriterGone)
}

/// A recorder named `name` that refuses to start if told, and whose recording fails `fails_after`
/// its start and refuses to stop if told.
#[derive(Debug, Clone)]
struct Test {
    name: &'static str,
    log: Log,
    refuses_start: bool,
    fails_after: Option<Duration>,
    refuses_stop: bool,
}

impl Test {
    fn new(name: &'static str, log: &Log) -> Self {
        Self {
            name,
            log: log.clone(),
            refuses_start: false,
            fails_after: None,
            refuses_stop: false,
        }
    }
}

impl Recorder for Test {
    type Recording = Self;

    fn start(
        &mut self,
        _: Instant,
        _: &Entrances,
    ) -> impl Future<Output = Result<Self, PlayError>> + Send {
        self.log.record(format!("start {}", self.name));
        future::ready(if self.refuses_start {
            Err(failure())
        } else {
            Ok(self.clone())
        })
    }
}

impl Recording for Test {
    async fn failed(&mut self) -> PlayError {
        match self.fails_after {
            Some(after) => {
                tokio::time::sleep(after).await;
                self.log.record(format!("{} failed", self.name));
                failure()
            }
            None => future::pending().await,
        }
    }

    fn stop(self) -> impl Future<Output = Result<(), PlayError>> + Send {
        self.log.record(format!("stop {}", self.name));
        future::ready(if self.refuses_stop {
            Err(failure())
        } else {
            Ok(())
        })
    }
}

#[tokio::test(start_paused = true)]
async fn two_recorders_start_in_order_and_the_first_stops_again_if_the_second_cannot_start() {
    let log = Log::default();
    let mut both = (Test::new("a", &log), Test::new("b", &log));
    let recording = both
        .start(Instant::now(), &Entrances::of(&[]))
        .await
        .expect("started");
    recording.stop().await.expect("stopped");
    assert_eq!(log.calls(), ["start a", "start b", "stop a", "stop b"]);

    let log = Log::default();
    let mut second = Test::new("b", &log);
    second.refuses_start = true;
    let mut both = (Test::new("a", &log), second);
    let refused = both.start(Instant::now(), &Entrances::of(&[])).await;
    assert!(matches!(refused, Err(PlayError::Traffic(_))), "{refused:?}");
    assert_eq!(log.calls(), ["start a", "start b", "stop a"]);
}

#[tokio::test(start_paused = true)]
async fn two_recordings_fail_when_either_fails_and_both_stop_whatever_either_does() {
    let log = Log::default();
    let (mut first, mut second) = (Test::new("a", &log), Test::new("b", &log));
    first.fails_after = Some(Duration::from_secs(9));
    second.fails_after = Some(Duration::from_secs(4));
    first.refuses_stop = true;
    let mut both = (first, second)
        .start(Instant::now(), &Entrances::of(&[]))
        .await
        .expect("started");
    let start = Instant::now();
    both.failed().await;
    assert_eq!(start.elapsed(), Duration::from_secs(4), "the first to fail");
    let stopped = both.stop().await;
    assert!(stopped.is_err(), "the first's refusal is reported");
    assert_eq!(
        log.calls(),
        ["start a", "start b", "b failed", "stop a", "stop b"]
    );
}

/// A writer without files, for work that writes nothing.
fn idle_writer() -> csv::Writer {
    let (rows, writer) = csv::start::<NoRow>("test rows", &[]).expect("started");
    drop(rows);
    writer
}

/// A row nobody writes.
#[derive(Debug)]
struct NoRow;

impl csv::Record for NoRow {
    fn file(&self) -> usize {
        0
    }

    fn write(&self, _: &mut ::csv::Writer<std::fs::File>) -> Result<(), ::csv::Error> {
        Ok(())
    }
}

/// What a work that fails fails with: its own error.
fn not_held() -> RecorderError<TrafficError> {
    TrafficError::Socket(NotHeld(EUD_7).into()).into()
}

/// Node 7's EUD's namespace, which no testbed of these tests holds.
const EUD_7: Netns = Netns::Eud(node_id(7));

/// Whether `failed` is its work's panic.
fn is_panic<W>(failed: &RecorderError<W>) -> bool {
    matches!(failed, RecorderError::Thread(ThreadFailure::Task(e)) if e.is_panic())
}

#[tokio::test]
async fn threaded_work_that_fails_reports_why_and_work_stopped_first_stops_cleanly() {
    let mut failing =
        Threaded::spawn("failing", idle_writer(), async { not_held() }).expect("spawned");
    let failed = failing.work_failed().await;
    assert!(
        matches!(
            failed,
            RecorderError::Work(TrafficError::Socket(SocketError::NotHeld(NotHeld(EUD_7))))
        ),
        "{failed:?}"
    );
    failing
        .stop_work()
        .await
        .expect("stopped after its failure");

    let running = Threaded::spawn(
        "running",
        idle_writer(),
        future::pending::<RecorderError<TrafficError>>(),
    )
    .expect("spawned");
    running.stop_work().await.expect("stopped");
}

#[tokio::test]
async fn a_recording_dropped_without_its_stop_stops_its_work() {
    let dropped = CancellationToken::new();
    let work = {
        let guard = dropped.clone().drop_guard();
        async move {
            let _held = guard;
            future::pending::<RecorderError<TrafficError>>().await
        }
    };
    let threaded = Threaded::spawn("dropped", idle_writer(), work).expect("spawned");
    drop(threaded);
    tokio::time::timeout(Duration::from_secs(10), dropped.cancelled())
        .await
        .expect("the work goes with its recording");
}

/// Rows of the test that writes: a gate, at which the writer waits, writing nothing, until the
/// gate's sender is dropped; or a number.
#[derive(Debug)]
enum Numbered {
    Gate(std::sync::mpsc::Receiver<()>),
    Row(u32),
}

/// The record of [`Numbered`]'s file, which names its column.
#[derive(Debug, Deserialize)]
struct NumberedRecord {
    #[expect(dead_code, reason = "only its name is read, the file's column")]
    n: u32,
}

impl csv::Record for Numbered {
    fn file(&self) -> usize {
        0
    }

    fn write(&self, csv: &mut ::csv::Writer<std::fs::File>) -> Result<(), ::csv::Error> {
        match self {
            // Nothing is sent on it: it returns once the sender is gone.
            Self::Gate(gate) => match gate.recv() {
                Ok(()) | Err(std::sync::mpsc::RecvError) => Ok(()),
            },
            Self::Row(n) => csv.write_record([n.to_string()]),
        }
    }
}

#[tokio::test]
async fn a_stopped_works_rows_are_all_written_once_its_stop_returns() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("rows.csv");
    let (rows, writer) = csv::start::<Numbered>(
        "numbered rows",
        &[Some(
            FileSpec::new::<NumberedRecord>(path.clone()).expect("a record"),
        )],
    )
    .expect("started");
    // Dropped, it opens the gate, as the test does or unwinds.
    let (open, gate) = std::sync::mpsc::channel();
    // Cancelled as the recorder's thread drops its runtime and the task holding its guard: after
    // the work's task ended, and its `JoinHandle` holds its output.
    let dropped = CancellationToken::new();
    let (sent, mut counted) = watch::channel(0_u32);
    let work = {
        let held = dropped.clone().drop_guard();
        async move {
            drop(tokio::spawn(async move {
                let _held = held;
                future::pending::<()>().await;
            }));
            // The writer waits at the gate, and the rows pile up behind it.
            if let Err(writer) = rows.send(Numbered::Gate(gate)).await {
                return writer.into();
            }
            for n in 1..=u32::MAX {
                if let Err(writer) = rows.send(Numbered::Row(n)).await {
                    return writer.into();
                }
                sent.send_replace(n);
                tokio::task::yield_now().await;
            }
            future::pending().await
        }
    };
    let threaded = Threaded::<TrafficError>::spawn("numbering", writer, work).expect("spawned");
    counted
        .wait_for(|&n| n >= 100)
        .await
        .expect("the work counts");
    let mut stopping = pin!(threaded.stop_work());
    let stopped = tokio::select! {
        biased;
        // Once the work's task has ended, while the writer still waits at the gate: a stop that
        // does not wait for the writer returns here, before any row is written.
        stopped = &mut stopping => stopped,
        () = dropped.cancelled() => {
            drop(open);
            stopping.await
        }
    };
    stopped.expect("stopped");
    let last = *counted.borrow();
    let file = std::fs::read_to_string(&path).expect("the file");
    let mut lines = file.lines();
    assert_eq!(lines.next(), Some("n"), "the header first (ADR-111 item 9)");
    let numbers: Vec<u32> = lines.map(|n| n.parse().expect("a number")).collect();
    assert_eq!(
        numbers,
        (1..=last).collect::<Vec<_>>(),
        "every row sent is written"
    );
}

#[tokio::test]
async fn threaded_work_that_panics_fails_at_once_with_its_threads_failure() {
    // Work with a bug.
    let mut panicked =
        Threaded::<TrafficError>::spawn("panicking", idle_writer(), async { panic!("a bug") })
            .expect("spawned");
    let failed = tokio::time::timeout(Duration::from_secs(10), panicked.work_failed())
        .await
        .expect("the panic is reported before the stop");
    assert!(is_panic(&failed), "{failed:?}");
    panicked
        .stop_work()
        .await
        .expect("stopped after its failure");
}

/// The file of rows that fail, in `dir`.
fn failing_rows(dir: &std::path::Path) -> FileSpec {
    FileSpec::new::<FailingRecord>(dir.join("rows.csv")).expect("a record")
}

#[tokio::test]
async fn work_whose_writer_went_away_reports_the_writers_own_error() {
    let dir = tempfile::tempdir().expect("a directory");
    let (rows, writer) =
        csv::start::<Failing>("failing rows", &[Some(failing_rows(dir.path()))]).expect("started");
    let mut threaded = Threaded::<TrafficError>::spawn("writing", writer, async move {
        // The writer fails on the row and goes away; the next send finds it gone.
        let first = rows.send(Failing).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        let gone = first.and(rows.send(Failing).await);
        gone.map_or_else(RecorderError::from, |()| {
            RecorderError::Thread(ThreadFailure::Runtime(io::Error::other("not gone")))
        })
    })
    .expect("spawned");
    let failed = threaded.work_failed().await;
    assert!(matches!(failed, RecorderError::Rows(_)), "{failed:?}");
}

/// A row whose writing fails.
#[derive(Debug)]
struct Failing;

/// The record of [`Failing`]'s file, which names its column.
#[derive(Debug, Deserialize)]
struct FailingRecord {
    #[expect(dead_code, reason = "only its name is read, the file's column")]
    a: u8,
}

impl csv::Record for Failing {
    fn file(&self) -> usize {
        0
    }

    fn write(&self, _: &mut ::csv::Writer<std::fs::File>) -> Result<(), ::csv::Error> {
        Err(::csv::Error::from(io::Error::other("the disk is full")))
    }
}

/// Waits for `recording` to fail, each wait cancelled once polled, as a `select!` cancels it when
/// another branch ends at that moment, until `until(recording)`. Each wait must still be waiting.
async fn cancel_waits_until<R: Recording>(recording: &mut R, until: impl Fn(&R) -> bool) {
    future::poll_fn(|cx| {
        let polled = pin!(recording.failed()).poll(cx);
        assert!(polled.is_pending(), "a wait cancelled before it ended");
        if until(recording) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
}

/// Whether a wait for `threaded` to fail joins its threads, its work having found its writer gone.
fn joining<W>(threaded: &Threaded<W>) -> bool {
    match threaded.work {
        Work::Running(_) => false,
        Work::WriterGone => true,
        Work::Done => panic!("done while the blocking thread was held"),
    }
}

/// Work whose rows' writer fails on the first row, and which then fails as it finds the writer
/// gone, with its files in `dir`.
fn writing_to_a_writer_that_goes(dir: &std::path::Path) -> Threaded<TrafficError> {
    let (rows, writer) =
        csv::start::<Failing>("failing rows", &[Some(failing_rows(dir))]).expect("started");
    Threaded::spawn("writing", writer, async move {
        // The writer goes once it failed on the first row; a send then fails at once, or once the
        // writer is gone if it waits for room.
        loop {
            if let Err(gone) = rows.send(Failing).await {
                return gone.into();
            }
        }
    })
    .expect("spawned")
}

/// Work that panics once told, as a bug that shows only later.
fn panicking_when_told() -> (oneshot::Sender<()>, Threaded<TrafficError>) {
    let (tell, told) = oneshot::channel::<()>();
    let threaded = Threaded::spawn("panicking", idle_writer(), async move {
        drop(told.await);
        panic!("a bug in the work")
    })
    .expect("spawned");
    (tell, threaded)
}

// A panic comes with its work's task (`JoinError::is_panic`), with no join to wait for (ADR-157,
// *Findings*): its cancelled waits are tested without one, and the tests that hold a join hold a
// writer gone's.

#[tokio::test]
async fn a_panic_whose_wait_was_cancelled_is_reported_by_the_stop() {
    let mut panicking =
        Threaded::<TrafficError>::spawn_until("panicking", idle_writer(), |stop| async move {
            stop.cancelled().await;
            panic!("a bug in the work, at its stop")
        })
        .expect("spawned");
    cancel_waits_until(&mut panicking, |_| true).await;
    let stopped = panicking.stop_work().await;
    assert!(
        matches!(&stopped, Err(failed) if is_panic(failed)),
        "{stopped:?}"
    );
}

#[tokio::test]
async fn a_panic_after_a_cancelled_wait_is_reported_by_the_next_wait() {
    let (tell, mut panicking) = panicking_when_told();
    cancel_waits_until(&mut panicking, |_| true).await;
    tell.send(()).expect("the work waits to be told");
    let failed = tokio::time::timeout(Duration::from_secs(10), panicking.work_failed())
        .await
        .expect("the panic is reported");
    assert!(is_panic(&failed), "{failed:?}");
    panicking
        .stop_work()
        .await
        .expect("stopped after its failure");
}

#[test]
fn a_writer_gone_whose_wait_was_cancelled_while_joining_is_reported_by_the_stop_with_its_error() {
    let (runtime, hold) = one_blocking_thread_held();
    let dir = tempfile::tempdir().expect("a directory");
    let stopped = runtime.block_on(async move {
        let mut gone = writing_to_a_writer_that_goes(dir.path());
        cancel_waits_until(&mut gone, joining).await;
        drop(hold);
        gone.stop_work().await
    });
    assert!(
        matches!(stopped, Err(RecorderError::Rows(_))),
        "{stopped:?}"
    );
}

#[test]
fn a_failure_whose_wait_was_cancelled_while_joining_is_reported_by_the_next_wait() {
    let (runtime, hold) = one_blocking_thread_held();
    let dir = tempfile::tempdir().expect("a directory");
    runtime.block_on(async move {
        let mut gone = writing_to_a_writer_that_goes(dir.path());
        cancel_waits_until(&mut gone, joining).await;
        // Queued after the join, it ends only once the join has.
        let joined = tokio::task::spawn_blocking(|| ());
        drop(hold);
        let failed = tokio::select! {
            biased;
            failed = gone.work_failed() => failed,
            _ = joined => panic!("the threads were joined, and the failure lost"),
        };
        assert!(matches!(failed, RecorderError::Rows(_)), "{failed:?}");
        gone.stop_work().await.expect("stopped after its failure");
    });
}

#[test]
fn two_recordings_report_on_their_stop_a_failure_one_was_joining_when_the_other_failed() {
    let (runtime, hold) = one_blocking_thread_held();
    let dir = tempfile::tempdir().expect("a directory");
    let stopped = runtime.block_on(async move {
        let (fail, told) = oneshot::channel::<()>();
        let failing = Threaded::spawn("failing", idle_writer(), async move {
            drop(told.await);
            not_held()
        })
        .expect("spawned");
        let gone = writing_to_a_writer_that_goes(dir.path());
        let mut both = (failing, gone);
        cancel_waits_until(&mut both, |(_, gone)| joining(gone)).await;
        fail.send(()).expect("the work waits to be told");
        let failed = both.failed().await;
        assert!(
            matches!(
                failed,
                PlayError::Traffic(RecorderError::Work(TrafficError::Socket(_)))
            ),
            "the first failure: {failed:?}"
        );
        drop(hold);
        both.stop().await
    });
    assert!(
        matches!(&stopped, Err(PlayError::Traffic(RecorderError::Rows(_)))),
        "{stopped:?}"
    );
}

#[tokio::test]
#[should_panic = "Cannot drop a runtime in a context where blocking is not allowed"]
async fn a_runtime_dropped_in_async_code_panics() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    drop(runtime);
}

#[tokio::test]
async fn a_runtime_dropped_on_its_way_to_its_thread_is_shut_down_and_its_work_dropped() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    let work = runtime.spawn(future::pending::<()>());
    drop(Moving(Some(runtime)));
    let dropped = work.await;
    assert!(
        dropped
            .as_ref()
            .is_err_and(tokio::task::JoinError::is_cancelled),
        "{dropped:?}"
    );
}

/// Each failure every recorder shares, with its label.
fn shared<W>() -> [(RecorderError<W>, &'static str); 3] {
    [
        (RecorderError::WriterGone, "rows-writer-gone"),
        (
            RecorderError::Rows(CsvError::Thread(io::Error::other("no thread"))),
            "thread",
        ),
        (
            RecorderError::Thread(ThreadFailure::Runtime(io::Error::other("no runtime"))),
            "runtime",
        ),
    ]
}

/// Asserts each of `failures` has its label, and the run's `run`.
#[track_caller]
fn assert_labels<W: WorkError>(
    failures: impl IntoIterator<Item = (RecorderError<W>, &'static str)>,
    run: &str,
) where
    PlayError: From<RecorderError<W>>,
{
    for (failed, kind) in failures {
        let case = format!("{failed:?}");
        assert_eq!(failed.kind(), kind, "{case}");
        assert_eq!(PlayError::from(failed).kind(), run, "{case}");
    }
}

/// An I/O error.
fn down() -> io::Error {
    io::Error::other("down")
}

#[rstest]
#[case::a_traffic_socket(
    TrafficError::Socket(NotHeld(EUD_7).into()),
    "netns-not-held",
    "traffic-failed"
)]
#[case::a_flows_receive(
    TrafficError::Receive {
        flow: flow_name("probe"),
        source: down(),
    },
    "flow-receive-failed",
    "traffic-failed"
)]
#[case::a_flows_accept(
    TrafficError::Accept {
        flow: flow_name("bulk"),
        source: down(),
    },
    "flow-accept-failed",
    "traffic-failed"
)]
#[case::a_metrics_socket(
    MetricsError::Open {
        node: node_id(4),
        source: OpenError::Netlink(NetlinkError::NoReply),
    },
    "no-reply",
    "metrics-failed"
)]
#[case::a_container_without_its_cgroup(
    MemoryError::NoCgroup {
        node: node_id(4),
        path: PathBuf::from("/sys/fs/cgroup/machine.slice/container@skein-4.service"),
    },
    "memory-no-cgroup",
    "memory-failed"
)]
#[case::a_containers_memory_unreadable(
    MemoryError::Unreadable {
        node: node_id(4),
        source: AccountError::Parse {
            path: PathBuf::from("/sys/fs/cgroup/machine.slice/container@skein-4.service/memory.stat"),
            source: MemoryFileError::Missing("kernel"),
        },
    },
    "memory-unreadable",
    "memory-failed"
)]
#[case::the_frames_bind(
    AirtimeError::Bind {
        path: PathBuf::from("/run/wmediumd/frames.sock"),
        source: down(),
    },
    "frames-bind",
    "airtime-failed"
)]
#[case::a_frames_receive(AirtimeError::Receive(down()), "frames-receive", "airtime-failed")]
#[case::the_frames_shutdown(AirtimeError::Shutdown(down()), "frames-shutdown", "airtime-failed")]
fn a_recorders_failure_has_its_own_label_and_the_run_names_the_recorder<W: WorkError>(
    #[case] failed: W,
    #[case] kind: &'static str,
    #[case] run: &str,
) where
    PlayError: From<RecorderError<W>>,
{
    assert_labels([(RecorderError::Work(failed), kind)], run);
}

#[rstest]
#[case::traffic(shared::<TrafficError>(), "traffic-failed")]
#[case::metrics(shared::<MetricsError>(), "metrics-failed")]
#[case::memory(shared::<MemoryError>(), "memory-failed")]
#[case::airtime(shared::<AirtimeError>(), "airtime-failed")]
fn a_failure_every_recorder_shares_has_its_label_and_the_run_names_the_recorder<W: WorkError>(
    #[case] failures: [(RecorderError<W>, &'static str); 3],
    #[case] run: &str,
) where
    PlayError: From<RecorderError<W>>,
{
    assert_labels(failures, run);
}

/// A problem of the tests: its kind, and its number in the test.
#[derive(Debug, Error)]
#[error("problem {1}")]
struct Problem(&'static str, u32);

impl Counted for Problem {
    const LOGGED_AS: &'static str = "test problems";

    fn kind(&self) -> &'static str {
        self.0
    }
}

#[test]
fn problems_are_counted_by_kind_and_logged_with_the_last_of_each_every_so_many_ticks() {
    let mut problems = ByKind::new(3);
    let log = fakes::logged(|| {
        problems.extend([Problem("a", 1), Problem("b", 2), Problem("a", 3)]);
        assert_eq!(problems.counts(), [("a", 2), ("b", 1)]);
        problems.tick();
        problems.tick();
    });
    assert_eq!(log, "", "not before the third tick");
    let log = fakes::logged(|| problems.tick());
    for line in [
        "test problems kind=a count=2 error=problem 3",
        "test problems kind=b count=1 error=problem 2",
    ] {
        assert!(log.contains(line), "{line:?} in {log}");
    }
    assert_eq!(problems.counts(), []);
    // The ticks start again from the log.
    let log = fakes::logged(|| {
        problems.add(Problem("c", 4));
        problems.tick();
        problems.tick();
    });
    assert_eq!((log.as_str(), problems.counts()), ("", vec![("c", 1)]));
}

#[rstest]
#[case::none(vec![], None)]
#[case::one(vec![Problem("a", 1)], Some("test problems kind=a count=1 error=problem 1"))]
fn the_problems_left_are_logged_when_the_counts_go(
    #[case] problems: Vec<Problem>,
    #[case] expected: Option<&str>,
) {
    let log = fakes::logged(|| {
        let mut counts = ByKind::new(60);
        counts.extend(problems);
        drop(counts);
    });
    match expected {
        None => assert_eq!(log, ""),
        Some(line) => assert!(log.contains(line), "{line:?} in {log}"),
    }
}

#[test]
fn a_failure_after_the_reported_one_is_logged_with_its_kind_and_sources() {
    let log = fakes::logged(|| {
        log_unreported(Ok(()), ALSO_FAILED);
        log_unreported(Err(failure()), ALSO_FAILED);
    });
    // After the time: one line, for the failure alone.
    assert_eq!(
        log.split_once(' ').map(|(_, line)| line),
        Some(
            "ERROR skein_sim::testbed::recorder: a recorder failed too error=the run's traffic \
             error.sources=[the rows' writer stopped] kind=\"traffic-failed\"\n"
        ),
        "{log}"
    );
}
