// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of recorders, together and on their threads.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::*;
use crate::testbed::csv::{self, FileSpec};
use crate::testbed::traffic::TrafficError;

/// What a test recorder did, in order, by name.
type Log = Arc<Mutex<Vec<String>>>;

fn logged(log: &Log) -> Vec<String> {
    log.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn note(log: &Log, what: String) {
    log.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(what);
}

fn failure() -> PlayError {
    PlayError::Traffic(TrafficError::WriterGone)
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

    fn start(&mut self, _: Instant) -> impl Future<Output = Result<Self, PlayError>> + Send {
        note(&self.log, format!("start {}", self.name));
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
                note(&self.log, format!("{} failed", self.name));
                failure()
            }
            None => future::pending().await,
        }
    }

    fn stop(self) -> impl Future<Output = Result<(), PlayError>> + Send {
        note(&self.log, format!("stop {}", self.name));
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
    let recording = both.start(Instant::now()).await.expect("started");
    recording.stop().await.expect("stopped");
    assert_eq!(logged(&log), ["start a", "start b", "stop a", "stop b"]);

    let log = Log::default();
    let mut second = Test::new("b", &log);
    second.refuses_start = true;
    let mut both = (Test::new("a", &log), second);
    let refused = both.start(Instant::now()).await;
    assert!(matches!(refused, Err(PlayError::Traffic(_))), "{refused:?}");
    assert_eq!(logged(&log), ["start a", "start b", "stop a"]);
}

#[tokio::test(start_paused = true)]
async fn two_recordings_fail_when_either_fails_and_both_stop_whatever_either_does() {
    let log = Log::default();
    let (mut first, mut second) = (Test::new("a", &log), Test::new("b", &log));
    first.fails_after = Some(Duration::from_secs(9));
    second.fails_after = Some(Duration::from_secs(4));
    first.refuses_stop = true;
    let mut both = (first, second)
        .start(Instant::now())
        .await
        .expect("started");
    let start = Instant::now();
    both.failed().await;
    assert_eq!(start.elapsed(), Duration::from_secs(4), "the first to fail");
    let stopped = both.stop().await;
    assert!(stopped.is_err(), "the first's refusal is reported");
    assert_eq!(
        logged(&log),
        ["start a", "start b", "b failed", "stop a", "stop b"]
    );
}

/// A writer without files, for work that writes nothing.
fn idle_writer() -> csv::Writer {
    let (sink, writer) = csv::start::<NoRow>("test rows", &[]).expect("started");
    drop(sink);
    writer
}

/// A row nobody writes.
#[derive(Debug)]
struct NoRow;

impl csv::Record for NoRow {
    fn write(&self, _: &mut ::csv::Writer<std::fs::File>) -> Result<(), ::csv::Error> {
        Ok(())
    }
}

#[tokio::test]
async fn threaded_work_that_fails_reports_why_and_work_stopped_first_stops_cleanly() {
    let mut failing = Threaded::spawn("failing", idle_writer(), || async {
        TrafficError::Thread(ThreadFailure::Runtime(io::Error::other("broken")))
    })
    .expect("spawned");
    let failed = failing.work_failed().await;
    assert_eq!(failed.kind(), "runtime");
    failing
        .stop_work()
        .await
        .expect("stopped after its failure");

    let running = Threaded::spawn("running", idle_writer(), || {
        future::pending::<TrafficError>()
    })
    .expect("spawned");
    running.stop_work().await.expect("stopped");
}

/// Work with a bug: it panics.
async fn panicking() -> TrafficError {
    panic!("a bug in the work")
}

#[tokio::test]
async fn threaded_work_that_panics_fails_at_once_with_its_threads_failure() {
    let mut panicked = Threaded::spawn("panicking", idle_writer(), panicking).expect("spawned");
    let failed = tokio::time::timeout(Duration::from_secs(10), panicked.work_failed())
        .await
        .expect("the panic is reported before the stop");
    assert!(
        matches!(&failed, TrafficError::Thread(ThreadFailure::Task(e)) if e.is_panic()),
        "{failed:?}"
    );
    panicked
        .stop_work()
        .await
        .expect("stopped after its failure");
}

#[tokio::test]
async fn work_whose_writer_went_away_reports_the_writers_own_error() {
    let dir = tempfile::tempdir().expect("a directory");
    let path = dir.path().join("rows.csv");
    let (sink, writer) = csv::start::<Failing>(
        "failing rows",
        &[Some(FileSpec {
            path,
            columns: &["a"],
        })],
    )
    .expect("started");
    let mut threaded = Threaded::spawn("writing", writer, move || async move {
        // The writer fails on the row and goes away; the next send finds it gone.
        let first = sink.send(0, Failing).await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        let gone = first.and(sink.send(0, Failing).await);
        gone.map_or_else(TrafficError::from, |()| {
            TrafficError::Thread(ThreadFailure::Runtime(io::Error::other("not gone")))
        })
    })
    .expect("spawned");
    let failed = threaded.work_failed().await;
    assert!(matches!(failed, TrafficError::Rows(_)), "{failed:?}");
}

/// A row whose writing fails.
#[derive(Debug)]
struct Failing;

impl csv::Record for Failing {
    fn write(&self, _: &mut ::csv::Writer<std::fs::File>) -> Result<(), ::csv::Error> {
        Err(::csv::Error::from(io::Error::other("the disk is full")))
    }
}
