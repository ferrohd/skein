// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a daemon's supervised tasks: each end before the stop reported with its task, the proof
//! that every task runs, and the shutdown's drain, on paused time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rstest::rstest;
use skein_common::testing::{assert_text_forms, secs};
use tokio::runtime::Handle;
use tokio::time::{Instant, sleep, timeout};

use super::*;
use crate::testing::{BusGone, BusGoneKind, failed};

const READER: TaskName = TaskName::new("reader");
const SERVER: TaskName = TaskName::new("server");

/// How a test's task ends, after its delay.
#[derive(Debug, Clone, Copy)]
enum End {
    /// It returns.
    Returns,
    /// It fails with an I/O error, "bus gone".
    Fails,
    /// It panics, "boom".
    Panics,
}

/// Spawns `task` on `supervisor`, which ends as `end` after `after`, or at the stop if that comes
/// first, then returns.
fn spawn_ending(supervisor: &mut Supervisor, task: TaskName, end: End, after: Duration) {
    supervisor.spawn(task, async move |stop: Stop| {
        tokio::select! {
            () = stop.requested() => return Ok(()),
            () = sleep(after) => {}
        }
        match end {
            End::Returns => Ok(()),
            End::Fails => Err(BusGone),
            End::Panics => panic!("boom"),
        }
    });
}

/// Spawns `task` on `supervisor`, which waits for the stop, then ends as `end` after `cleanup`.
fn spawn_ending_after_the_stop(
    supervisor: &mut Supervisor,
    task: TaskName,
    end: End,
    cleanup: Duration,
) {
    supervisor.spawn(task, async move |stop: Stop| {
        stop.requested().await;
        sleep(cleanup).await;
        match end {
            End::Returns => Ok(()),
            End::Fails => Err(BusGone),
            End::Panics => panic!("boom"),
        }
    });
}

/// What an end says: its kind, its message and its source's.
fn said(end: &TaskEnd) -> (TaskEndKind, String, Option<String>) {
    let source = std::error::Error::source(end).map(ToString::to_string);
    (end.kind(), end.to_string(), source)
}

#[rstest]
#[case::returned(
    End::Returns,
    TaskEndKind::Returned,
    "task reader returned before the stop",
    None
)]
#[case::failed(
    End::Fails,
    TaskEndKind::Failed,
    "task reader failed",
    Some("bus gone")
)]
#[case::panicked(End::Panics, TaskEndKind::Panicked, "task reader panicked: boom", None)]
#[tokio::test(start_paused = true)]
async fn a_task_that_ends_before_the_stop_is_reported_with_its_name(
    #[case] end: End,
    #[case] kind: TaskEndKind,
    #[case] message: &str,
    #[case] source: Option<&str>,
) {
    let start = Instant::now();
    let mut supervisor = Supervisor::new();
    spawn_ending(&mut supervisor, READER, end, secs(1.0));
    spawn_ending_after_the_stop(&mut supervisor, SERVER, End::Returns, Duration::ZERO);
    let ended = supervisor.ended().await;
    assert_eq!(start.elapsed(), secs(1.0));
    assert_eq!(ended.task(), READER);
    assert_eq!(
        said(&ended),
        (kind, message.to_owned(), source.map(str::to_owned))
    );
    let Drained::SeenBefore { first, drained } = supervisor.shut_down().await else {
        panic!("the end stays reported in the drain");
    };
    assert_eq!((first.task(), first.kind()), (READER, kind));
    assert!(drained.is_empty(), "the server returned at the stop");
}

#[rstest]
#[case::returned(End::Returns, None)]
#[case::failed(End::Fails, Some("bus-gone"))]
#[case::panicked(End::Panics, None)]
#[tokio::test(start_paused = true)]
async fn a_failed_tasks_end_has_its_errors_own_kind(#[case] end: End, #[case] cause: Option<&str>) {
    let mut supervisor = Supervisor::new();
    spawn_ending(&mut supervisor, READER, end, secs(1.0));
    let ended = supervisor.ended().await;
    assert_eq!(ended.cause().map(TaskCause::as_str), cause);
}

#[test]
fn a_failed_end_built_for_a_test_has_its_errors_kind_as_its_cause() {
    let end = failed(READER, BusGone);
    assert_eq!(
        (end.kind(), end.cause().map(TaskCause::as_str)),
        (TaskEndKind::Failed, Some("bus-gone"))
    );
}

#[test]
fn the_test_tasks_error_kind_prints_as_its_label_and_parses_back() {
    assert_text_forms::<BusGoneKind>(&["bus-gone"]);
}

#[tokio::test(start_paused = true)]
async fn a_task_that_cannot_fail_is_supervised_too() {
    let mut supervisor = Supervisor::new();
    supervisor.spawn(READER, async |stop: Stop| {
        stop.requested().await;
        Ok::<(), !>(())
    });
    assert!(matches!(supervisor.shut_down().await, Drained::Clean));
}

#[tokio::test(start_paused = true)]
async fn a_task_end_is_not_lost_when_its_wait_is_dropped() {
    let start = Instant::now();
    let mut supervisor = Supervisor::new();
    spawn_ending(&mut supervisor, READER, End::Fails, secs(2.0));
    assert!(
        timeout(secs(1.0), supervisor.ended()).await.is_err(),
        "not yet"
    );
    assert_eq!(supervisor.ended().await.kind(), TaskEndKind::Failed);
    assert_eq!(start.elapsed(), secs(2.0));
}

#[tokio::test(start_paused = true)]
async fn no_end_comes_while_every_task_runs_or_there_is_none() {
    let mut idle = Supervisor::new();
    assert!(timeout(secs(3600.0), idle.ended()).await.is_err());
    let mut running = Supervisor::new();
    spawn_ending_after_the_stop(&mut running, READER, End::Returns, Duration::ZERO);
    assert!(timeout(secs(3600.0), running.ended()).await.is_err());
}

#[tokio::test(start_paused = true)]
async fn healthy_while_every_task_runs() {
    let mut supervisor = Supervisor::new();
    spawn_ending_after_the_stop(&mut supervisor, READER, End::Returns, Duration::ZERO);
    spawn_ending_after_the_stop(&mut supervisor, SERVER, End::Returns, Duration::ZERO);
    sleep(secs(10.0)).await;
    assert!(supervisor.healthy().is_ok());
}

#[rstest]
#[case::returned(End::Returns, TaskEndKind::Returned)]
#[case::failed(End::Fails, TaskEndKind::Failed)]
#[case::panicked(End::Panics, TaskEndKind::Panicked)]
#[tokio::test(start_paused = true)]
async fn not_healthy_once_a_task_has_ended(#[case] end: End, #[case] kind: TaskEndKind) {
    let mut supervisor = Supervisor::new();
    spawn_ending_after_the_stop(&mut supervisor, SERVER, End::Returns, Duration::ZERO);
    spawn_ending(&mut supervisor, READER, end, secs(1.0));
    assert!(supervisor.healthy().is_ok(), "both run");
    sleep(secs(2.0)).await;
    let ended = supervisor
        .healthy()
        .map(drop)
        .map_err(|e| (e.task(), e.kind()));
    assert_eq!(ended, Err((READER, kind)));
}

#[tokio::test(start_paused = true)]
async fn the_first_failure_stays_reported_to_every_later_ask() {
    let mut supervisor = Supervisor::new();
    spawn_ending(&mut supervisor, READER, End::Panics, secs(1.0));
    spawn_ending(&mut supervisor, SERVER, End::Fails, secs(2.0));
    sleep(secs(3.0)).await;
    let first = |ended: Result<(), TaskEnd>| ended.map_err(|e| (e.task(), e.kind()));
    let reader = Err((READER, TaskEndKind::Panicked));
    assert_eq!(
        first(supervisor.healthy().map(drop)),
        reader,
        "the first ping"
    );
    assert_eq!(
        first(supervisor.healthy().map(drop)),
        reader,
        "the next ping"
    );
    let start = Instant::now();
    let ended = supervisor.ended().await;
    assert_eq!(
        (ended.task(), ended.kind()),
        (READER, TaskEndKind::Panicked)
    );
    assert_eq!(start.elapsed(), Duration::ZERO, "at once");
}

#[rstest]
#[case::returned(End::Returns, TaskEndKind::Returned)]
#[case::failed(End::Fails, TaskEndKind::Failed)]
#[case::panicked(End::Panics, TaskEndKind::Panicked)]
#[tokio::test(start_paused = true)]
async fn a_task_that_ended_before_the_stop_unread_is_a_failure_in_the_drain(
    #[case] end: End,
    #[case] kind: TaskEndKind,
) {
    let mut supervisor = Supervisor::new();
    spawn_ending(&mut supervisor, READER, end, secs(1.0));
    // Nobody asks: the end is read first in the drain, after the stop.
    sleep(secs(2.0)).await;
    let Drained::Failed(failed) = supervisor.shut_down().await else {
        panic!("the reader ended before the stop");
    };
    let ends: Vec<_> = failed.iter().map(|e| (e.task(), e.kind())).collect();
    assert_eq!(ends, [(READER, kind)]);
}

#[tokio::test(start_paused = true)]
async fn the_drain_waits_for_each_tasks_cleanup_and_leaves_no_task() {
    let mut supervisor = Supervisor::new();
    spawn_ending_after_the_stop(&mut supervisor, READER, End::Returns, secs(1.0));
    spawn_ending_after_the_stop(&mut supervisor, SERVER, End::Returns, secs(3.0));
    sleep(secs(5.0)).await;
    let start = Instant::now();
    assert!(matches!(supervisor.shut_down().await, Drained::Clean));
    assert_eq!(start.elapsed(), secs(3.0));
    assert_eq!(Handle::current().metrics().num_alive_tasks(), 0);
}

#[tokio::test(start_paused = true)]
async fn the_drain_reports_each_task_that_fails_or_panics_after_the_stop() {
    let mut supervisor = Supervisor::new();
    spawn_ending_after_the_stop(&mut supervisor, READER, End::Fails, secs(1.0));
    spawn_ending_after_the_stop(&mut supervisor, SERVER, End::Panics, secs(2.0));
    let Drained::Failed(failed) = supervisor.shut_down().await else {
        panic!("two tasks failed");
    };
    let ends: Vec<_> = failed.iter().map(|e| (e.task(), e.kind())).collect();
    assert_eq!(
        ends,
        [
            (READER, TaskEndKind::Failed),
            (SERVER, TaskEndKind::Panicked)
        ]
    );
}

#[tokio::test(start_paused = true)]
#[should_panic(expected = "a task named reader is on the supervisor already")]
async fn a_second_task_of_one_name_panics() {
    let mut supervisor = Supervisor::new();
    spawn_ending_after_the_stop(&mut supervisor, READER, End::Returns, Duration::ZERO);
    spawn_ending_after_the_stop(&mut supervisor, READER, End::Returns, Duration::ZERO);
}

#[tokio::test(start_paused = true)]
#[should_panic(expected = "a task named reader is on the supervisor already")]
async fn a_task_that_ended_unreported_keeps_its_name() {
    let mut supervisor = Supervisor::new();
    spawn_ending(&mut supervisor, READER, End::Returns, secs(1.0));
    sleep(secs(2.0)).await;
    spawn_ending_after_the_stop(&mut supervisor, READER, End::Returns, Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn a_name_is_free_again_once_its_end_is_reported() {
    let mut supervisor = Supervisor::new();
    spawn_ending(&mut supervisor, READER, End::Returns, secs(1.0));
    assert_eq!(supervisor.ended().await.task(), READER);
    spawn_ending_after_the_stop(&mut supervisor, READER, End::Fails, secs(1.0));
    let Drained::SeenBefore { first, drained } = supervisor.shut_down().await else {
        panic!("the second reader failed in the drain");
    };
    let drained: Vec<_> = drained.iter().map(|e| (e.task(), e.kind())).collect();
    assert_eq!(
        ((first.task(), first.kind()), drained),
        (
            (READER, TaskEndKind::Returned),
            vec![(READER, TaskEndKind::Failed)]
        ),
        "the first reader's end, reported before the stop, then the second's"
    );
}

/// Sets its flag when dropped.
struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[tokio::test(start_paused = true)]
async fn dropping_the_supervisor_aborts_its_tasks() {
    let dropped = Arc::new(AtomicBool::new(false));
    let mut supervisor = Supervisor::new();
    let flag = Arc::clone(&dropped);
    supervisor.spawn(READER, async move |_stop| {
        let _held = Dropped(flag);
        std::future::pending::<Result<(), !>>().await
    });
    sleep(secs(1.0)).await;
    drop(supervisor);
    sleep(secs(1.0)).await;
    assert!(dropped.load(Ordering::SeqCst), "its future dropped");
    assert_eq!(Handle::current().metrics().num_alive_tasks(), 0);
}

#[rstest]
#[case::returned(TaskEnd::Returned { task: READER }, TaskEndKind::Returned, "task reader returned before the stop")]
#[case::failed(failed(READER, BusGone), TaskEndKind::Failed, "task reader failed")]
#[case::panicked(
    TaskEnd::Panicked { task: READER, message: PanicMessage::of(Box::new("boom")) },
    TaskEndKind::Panicked,
    "task reader panicked: boom"
)]
#[case::aborted(TaskEnd::Aborted { task: READER }, TaskEndKind::Aborted, "task reader was aborted")]
fn each_task_end_has_its_kind_and_says_which_task(
    #[case] end: TaskEnd,
    #[case] kind: TaskEndKind,
    #[case] message: &str,
) {
    assert_eq!(
        (end.task(), end.kind(), end.to_string()),
        (READER, kind, message.to_owned())
    );
}

#[test]
fn task_end_kinds_print_as_their_labels_and_parse_back() {
    assert_text_forms::<TaskEndKind>(&[
        "task-returned",
        "task-failed",
        "task-panicked",
        "task-aborted",
    ]);
}
