// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a daemon's life on paused time: the watchdog's ping gated on every task running, the
//! stop by a signal and its drain, and the ends that are failures.

use std::backtrace::{Backtrace, BacktraceStatus};
use std::future;
use std::io;
use std::time::Duration;

use rstest::rstest;
use skein_common::non_empty::NonEmpty;
use skein_common::testing::{logged, secs};
use thiserror::Error;
use tokio::time::{sleep, sleep_until};

use super::*;
use crate::testing::{self, BusGone, FailingNotifier, RecordingNotifier};
use crate::{TaskEndKind, TaskName};

const READER: TaskName = TaskName::new("reader");

/// A test daemon's main loop's error.
#[derive(Debug, Error)]
enum LoopError {
    #[error(transparent)]
    Task(#[from] TaskEnd),
}

/// Completes at `at`, or never without it.
async fn due(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at).await,
        None => future::pending().await,
    }
}

/// A daemon's main loop as a daemon writes it: pings the watchdog when due, and returns at the
/// stop, or with a task's end.
async fn main_loop<N: Notifier>(daemon: &mut Daemon<N>) -> Result<(), LoopError> {
    let stop = daemon.stop();
    loop {
        let ping = daemon.next_ping();
        tokio::select! {
            () = stop.requested() => return Ok(()),
            end = daemon.supervisor().ended() => return Err(end.into()),
            () = due(ping) => {
                let _pinged = daemon.ping(Instant::now())?;
            }
        }
    }
}

/// How a test's task ends.
#[derive(Debug, Clone, Copy)]
enum End {
    Returns,
    Fails,
    Panics,
}

/// Spawns `READER` on `daemon`, which ends as `end` after `after`, before the stop, or at the stop
/// if that comes first.
fn spawn_ending<N: Notifier>(daemon: &mut Daemon<N>, end: End, after: Duration) {
    daemon.supervisor().spawn(READER, async move |stop: Stop| {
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

/// Spawns `READER` on `daemon`, which waits for the stop, then ends as `end` after `cleanup`.
fn spawn_ending_after_the_stop<N: Notifier>(daemon: &mut Daemon<N>, end: End, cleanup: Duration) {
    daemon.supervisor().spawn(READER, async move |stop: Stop| {
        stop.requested().await;
        sleep(cleanup).await;
        match end {
            End::Returns => Ok(()),
            End::Fails => Err(BusGone),
            End::Panics => panic!("boom"),
        }
    });
}

/// The notices of `notifier`, each at its time from `start`.
fn notices(notifier: &RecordingNotifier, start: Instant) -> Vec<(Duration, Notice)> {
    notifier
        .notices()
        .into_iter()
        .map(|(at, notice)| (at.duration_since(start), notice))
        .collect()
}

#[rstest]
#[case::returned(End::Returns, TaskEndKind::Returned)]
#[case::failed(End::Fails, TaskEndKind::Failed)]
#[case::panicked(End::Panics, TaskEndKind::Panicked)]
#[tokio::test(start_paused = true)]
async fn no_ping_once_a_task_has_ended(#[case] end: End, #[case] kind: TaskEndKind) {
    let start = Instant::now();
    let notifier = RecordingNotifier::default();
    let mut daemon = testing::daemon(notifier.clone(), Some(secs(10.0)).into());
    spawn_ending(&mut daemon, end, secs(1.0));
    assert!(daemon.ping(start).is_ok(), "every task runs");
    sleep(secs(2.0)).await;
    let refused = daemon.ping(Instant::now()).map(drop).map_err(|e| e.kind());
    assert_eq!(refused, Err(kind));
    sleep(secs(5.0)).await;
    let still_refused = daemon.ping(Instant::now()).map(drop).map_err(|e| e.kind());
    assert_eq!(still_refused, Err(kind), "a refused ping stays refused");
    assert_eq!(
        notices(&notifier, start),
        [(Duration::ZERO, Notice::Watchdog)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_ping_that_cannot_be_sent_is_no_failure() {
    let start = Instant::now();
    let mut daemon = testing::daemon(FailingNotifier, Some(secs(10.0)).into());
    let pinged = daemon.ping(start).map_err(|e| e.kind());
    assert_eq!(
        pinged,
        Ok(Pinged::Unsent {
            next: Some(start + secs(5.0))
        })
    );
    assert_eq!(daemon.next_ping(), Some(start + secs(5.0)));
}

#[tokio::test(start_paused = true)]
async fn a_main_loop_whose_pings_all_fail_runs_until_the_stop() {
    let start = Instant::now();
    let outcome = supervise(
        FailingNotifier,
        Some(secs(10.0)).into(),
        sleep(secs(60.0)),
        async |daemon: &mut Daemon<FailingNotifier>| main_loop(daemon).await,
    )
    .await;
    assert!(
        matches!(outcome.main, MainEnd::Stopped),
        "{:?}",
        outcome.main
    );
    assert_eq!(outcome.exit(), Exit::Success);
    assert_eq!(start.elapsed(), secs(60.0));
}

#[rstest]
#[case::returned(End::Returns, TaskEndKind::Returned)]
#[case::failed(End::Fails, TaskEndKind::Failed)]
#[case::panicked(End::Panics, TaskEndKind::Panicked)]
#[tokio::test(start_paused = true)]
async fn a_task_end_stays_a_failure_when_pings_fail(#[case] end: End, #[case] kind: TaskEndKind) {
    let mut daemon = testing::daemon(FailingNotifier, Some(secs(10.0)).into());
    spawn_ending(&mut daemon, end, secs(1.0));
    let unsent = daemon.ping(Instant::now());
    assert!(matches!(unsent, Ok(Pinged::Unsent { .. })), "{unsent:?}");
    sleep(secs(2.0)).await;
    let refused = daemon.ping(Instant::now()).map(drop).map_err(|e| e.kind());
    assert_eq!(refused, Err(kind));
}

#[tokio::test(start_paused = true)]
async fn ready_tells_the_service_manager() {
    let start = Instant::now();
    let notifier = RecordingNotifier::default();
    let daemon = testing::daemon(notifier.clone(), WatchdogTimeout::OFF);
    assert_eq!(daemon.ready().ok(), Some(Readied::Sent));
    assert_eq!(notices(&notifier, start), [(Duration::ZERO, Notice::Ready)]);
}

#[tokio::test(start_paused = true)]
async fn ready_is_not_sent_once_the_stop_is_requested() {
    let notifier = RecordingNotifier::default();
    let daemon = testing::daemon(notifier.clone(), WatchdogTimeout::OFF);
    daemon.stop().request();
    assert_eq!(daemon.ready().ok(), Some(Readied::Stopping));
    assert_eq!(notifier.notices(), []);
}

#[tokio::test(start_paused = true)]
async fn a_stop_drains_the_tasks_and_ends_cleanly() {
    let start = Instant::now();
    let notifier = RecordingNotifier::default();
    let outcome = supervise(
        notifier.clone(),
        Some(secs(10.0)).into(),
        sleep(secs(6.0)),
        async |daemon: &mut Daemon<RecordingNotifier>| {
            spawn_ending_after_the_stop(daemon, End::Returns, secs(1.0));
            main_loop(daemon).await
        },
    )
    .await;
    assert!(matches!(outcome.main, MainEnd::Stopped));
    assert!(matches!(outcome.drained, Drained::Clean));
    assert_eq!(outcome.exit(), Exit::Success);
    assert_eq!(start.elapsed(), secs(7.0), "the task's cleanup drained");
    assert_eq!(
        notices(&notifier, start),
        [
            (secs(0.0), Notice::Watchdog),
            (secs(5.0), Notice::Watchdog),
            (secs(6.0), Notice::Stopping),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_task_end_stops_the_daemon_with_a_failure() {
    let start = Instant::now();
    let notifier = RecordingNotifier::default();
    let outcome = supervise(
        notifier.clone(),
        Some(secs(10.0)).into(),
        sleep(secs(3600.0)),
        async |daemon: &mut Daemon<RecordingNotifier>| {
            spawn_ending(daemon, End::Panics, secs(1.0));
            main_loop(daemon).await
        },
    )
    .await;
    let MainEnd::Failed(LoopError::Task(end)) = &outcome.main else {
        panic!("the task's end: {:?}", outcome.main);
    };
    assert_eq!((end.task(), end.kind()), (READER, TaskEndKind::Panicked));
    assert_eq!(outcome.exit(), Exit::Failure);
    assert_eq!(
        notices(&notifier, start),
        [(secs(0.0), Notice::Watchdog), (secs(1.0), Notice::Stopping)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_main_loop_that_returns_before_the_stop_is_a_failure() {
    let notifier = RecordingNotifier::default();
    let outcome = supervise(
        notifier.clone(),
        WatchdogTimeout::OFF,
        sleep(secs(3600.0)),
        async |_daemon: &mut Daemon<RecordingNotifier>| Ok::<_, LoopError>(()),
    )
    .await;
    assert!(matches!(outcome.main, MainEnd::ReturnedBeforeTheStop));
    assert_eq!(outcome.exit(), Exit::Failure);
    let sent: Vec<_> = notifier.notices().into_iter().map(|(_, n)| n).collect();
    assert_eq!(sent, [Notice::Stopping]);
}

#[tokio::test(start_paused = true)]
async fn a_drain_with_a_failure_is_a_failure() {
    let outcome = supervise(
        RecordingNotifier::default(),
        WatchdogTimeout::OFF,
        sleep(secs(1.0)),
        async |daemon: &mut Daemon<RecordingNotifier>| {
            spawn_ending_after_the_stop(daemon, End::Fails, secs(1.0));
            main_loop(daemon).await
        },
    )
    .await;
    assert!(matches!(outcome.main, MainEnd::Stopped));
    let Drained::Failed(failed) = &outcome.drained else {
        panic!("the task failed in the drain");
    };
    let kinds: Vec<_> = failed.iter().map(TaskEnd::kind).collect();
    assert_eq!(kinds, [TaskEndKind::Failed]);
    assert_eq!(outcome.exit(), Exit::Failure);
}

#[rstest]
#[case::a_clean_stop(MainEnd::Stopped, Drained::Clean, Exit::Success)]
#[case::a_stop_whose_drain_failed(MainEnd::Stopped, failed_drain(), Exit::Failure)]
#[case::a_stop_after_a_failure_seen(MainEnd::Stopped, seen_before(), Exit::Failure)]
#[case::the_main_loops_error(MainEnd::Failed(bus_gone()), Drained::Clean, Exit::Failure)]
#[case::the_main_loops_error_and_a_failed_drain(
    MainEnd::Failed(bus_gone()),
    failed_drain(),
    Exit::Failure
)]
#[case::the_main_loops_error_after_a_failure_seen(
    MainEnd::Failed(bus_gone()),
    seen_before(),
    Exit::Failure
)]
#[case::a_return_before_the_stop(MainEnd::ReturnedBeforeTheStop, Drained::Clean, Exit::Failure)]
#[case::a_return_before_the_stop_and_a_failed_drain(
    MainEnd::ReturnedBeforeTheStop,
    failed_drain(),
    Exit::Failure
)]
#[case::a_return_before_the_stop_after_a_failure_seen(
    MainEnd::ReturnedBeforeTheStop,
    seen_before(),
    Exit::Failure
)]
fn the_exit_is_a_success_only_for_a_clean_stop(
    #[case] main: MainEnd<io::Error>,
    #[case] drained: Drained,
    #[case] exit: Exit,
) {
    assert_eq!(Outcome { main, drained }.exit(), exit);
}

#[tokio::test(start_paused = true)]
async fn a_task_that_returned_before_the_stop_unseen_makes_the_exit_a_failure() {
    let outcome = supervise(
        RecordingNotifier::default(),
        WatchdogTimeout::OFF,
        sleep(secs(2.0)),
        async |daemon: &mut Daemon<RecordingNotifier>| {
            spawn_ending(daemon, End::Returns, secs(1.0));
            // A main loop that waits for the stop alone: the return is read in the drain.
            daemon.stop().requested().await;
            Ok::<_, LoopError>(())
        },
    )
    .await;
    assert!(matches!(outcome.main, MainEnd::Stopped));
    let Drained::Failed(failed) = &outcome.drained else {
        panic!("the reader returned before the stop: {:?}", outcome.drained);
    };
    let ends: Vec<_> = failed.iter().map(|e| (e.task(), e.kind())).collect();
    assert_eq!(ends, [(READER, TaskEndKind::Returned)]);
    assert_eq!(outcome.exit(), Exit::Failure);
}

#[tokio::test(start_paused = true)]
async fn a_failure_seen_before_the_stop_leads_the_drains_report() {
    let outcome = supervise(
        RecordingNotifier::default(),
        WatchdogTimeout::OFF,
        sleep(secs(2.0)),
        async |daemon: &mut Daemon<RecordingNotifier>| {
            spawn_ending(daemon, End::Fails, secs(1.0));
            // A main loop that sees the end, yet waits for the stop and returns at it.
            let _seen = daemon.supervisor().ended().await;
            daemon.stop().requested().await;
            Ok::<_, LoopError>(())
        },
    )
    .await;
    assert!(matches!(outcome.main, MainEnd::Stopped));
    let Drained::SeenBefore { first, drained } = &outcome.drained else {
        panic!("the failure seen before the stop is in the drain's report");
    };
    assert_eq!((first.task(), first.kind()), (READER, TaskEndKind::Failed));
    assert!(drained.is_empty(), "{drained:?}");
    assert_eq!(outcome.exit(), Exit::Failure);
}

/// A main loop's error that holds a task's end as its source, as a daemon's error wraps one.
#[derive(Debug, Error)]
#[error("a supervised task ended")]
struct TaskEnded(#[source] TaskEnd);

impl HasKind for TaskEnded {
    type Kind = TaskEndKind;

    fn kind(&self) -> TaskEndKind {
        self.0.kind()
    }
}

impl HasKind for LoopError {
    type Kind = TaskEndKind;

    fn kind(&self) -> TaskEndKind {
        match self {
            Self::Task(end) => end.kind(),
        }
    }
}

/// The lines `outcome` logs at warning level and above: each one's message, then its fields.
fn logged_lines<E: HasKind + 'static>(outcome: Outcome<E>) -> Vec<(String, String)> {
    let mut exit = None;
    let log = logged(|| exit = Some(outcome.logged()));
    assert_eq!(exit, Some(Exit::Failure));
    log.lines()
        .filter_map(|line| line.split_once(": ").map(|(_, rest)| rest))
        .map(|rest| match rest.split_once(" kind=") {
            Some((message, fields)) => (message.to_owned(), format!("kind={fields}")),
            None => (rest.to_owned(), String::new()),
        })
        .collect()
}

/// The messages of the lines `outcome` logs at warning level and above.
fn logged_messages<E: HasKind + 'static>(outcome: Outcome<E>) -> Vec<String> {
    logged_lines(outcome)
        .into_iter()
        .map(|(message, _fields)| message)
        .collect()
}

/// `READER`'s end: it failed with "bus gone".
fn readers_failure() -> TaskEnd {
    testing::failed(READER, BusGone)
}

#[test]
fn a_task_end_that_is_the_main_loops_error_is_logged_once() {
    let outcome = Outcome {
        main: MainEnd::Failed(readers_failure()),
        drained: seen_before(),
    };
    assert_eq!(logged_messages(outcome), ["the main loop failed"]);
}

#[test]
fn a_task_end_the_main_loops_error_holds_is_logged_once() {
    let outcome = Outcome {
        main: MainEnd::Failed(TaskEnded(readers_failure())),
        drained: seen_before(),
    };
    assert_eq!(logged_messages(outcome), ["the main loop failed"]);
}

#[rstest]
#[case::the_main_loops_error(
    MainEnd::Failed(TaskEnded(readers_failure())),
    seen_before(),
    "the main loop failed"
)]
#[case::the_drain(MainEnd::Stopped, seen_before(), "a task failed")]
fn a_failed_tasks_own_kind_is_logged_as_its_cause(
    #[case] main: MainEnd<TaskEnded>,
    #[case] drained: Drained,
    #[case] message: &str,
) {
    let lines = logged_lines(Outcome { main, drained });
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].0, message);
    assert!(
        lines[0]
            .1
            .starts_with("kind=task-failed cause=bus-gone error="),
        "{lines:?}"
    );
}

#[test]
fn a_task_end_behind_a_transparent_wrapper_is_logged_twice() {
    // `#[error(transparent)]` forwards `source()` to the end's own source, so the end is no
    // source of main's error: the drain's line cannot know main logged it.
    let outcome = Outcome {
        main: MainEnd::Failed(LoopError::Task(readers_failure())),
        drained: seen_before(),
    };
    assert_eq!(
        logged_messages(outcome),
        ["the main loop failed", "a task failed"]
    );
}

#[test]
fn a_task_end_is_logged_when_the_main_loop_stopped() {
    let outcome = Outcome::<TaskEnded> {
        main: MainEnd::Stopped,
        drained: seen_before(),
    };
    assert_eq!(logged_messages(outcome), ["a task failed"]);
}

#[test]
fn every_end_of_the_drain_is_logged() {
    let outcome = Outcome::<TaskEnded> {
        main: MainEnd::Stopped,
        drained: Drained::Failed(NonEmpty::new(readers_failure())),
    };
    assert_eq!(logged_messages(outcome), ["a task failed"]);
}

#[tokio::test(start_paused = true)]
async fn a_name_used_again_fails_again_and_both_ends_are_logged() {
    let outcome = supervise(
        RecordingNotifier::default(),
        WatchdogTimeout::OFF,
        sleep(secs(2.0)),
        async |daemon: &mut Daemon<RecordingNotifier>| {
            spawn_ending(daemon, End::Returns, secs(1.0));
            let first = daemon.supervisor().ended().await;
            // `READER`'s name is free again once its end is reported: a second one runs.
            spawn_ending_after_the_stop(daemon, End::Fails, secs(1.0));
            daemon.stop().requested().await;
            Err(TaskEnded(first))
        },
    )
    .await;
    let lines = logged_lines(outcome);
    let messages: Vec<_> = lines.iter().map(|(message, _)| message.as_str()).collect();
    assert_eq!(messages, ["the main loop failed", "a task failed"]);
    assert!(
        lines[1]
            .1
            .starts_with("kind=task-failed cause=bus-gone error=task reader failed: bus gone"),
        "the second reader's failure: {lines:?}"
    );
}

/// What `run`'s panic hook logs while `panics` runs, whose panics are caught: the hook is the
/// process's meanwhile, then the one before is back. nextest runs each test in a process of its
/// own, so no other test's panic meets it.
fn logged_panics(panics: impl FnOnce()) -> String {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(log_panic));
    let log = logged(panics);
    std::panic::set_hook(before);
    log
}

#[test]
fn a_panic_is_logged_with_its_payload_location_thread_and_backtrace_as_fields() {
    let mut line = 0;
    let log = logged_panics(|| {
        line = line!() + 1;
        let _unwound = std::panic::catch_unwind(|| panic!("boom"));
        let _unwound = std::panic::catch_unwind(|| std::panic::panic_any(7_u8));
    });
    let events: Vec<_> = log
        .lines()
        .filter_map(|line| line.split_once(" ERROR ").map(|(_time, event)| event))
        .collect();
    let file = file!();
    let (boom, not_text) = (line, line.saturating_add(1));
    // The panics unwind this test's thread, named by libtest.
    let thread = format!(
        " thread={:?} thread_id={:?}",
        std::thread::current().name().unwrap_or("<unnamed>"),
        std::thread::current().id()
    );
    // Backtraces follow `RUST_BACKTRACE`, which this test does not set but its runner may.
    let captured = Backtrace::capture().status() == BacktraceStatus::Captured;
    assert_eq!(events.len(), 2, "{log}");
    for (event, (payload, at)) in events.iter().zip([
        ("\"boom\"", boom),
        ("\"a panic whose payload is no text\"", not_text),
    ]) {
        let expected = format!(
            "skein_runtime::daemon: a panic kind=panic payload={payload} location={file}:{at}:"
        );
        assert!(event.starts_with(&expected), "{event}\nwanted {expected}");
        let fields = event
            .split_once(&format!(":{at}:"))
            .map_or("", |(_, rest)| rest);
        assert!(fields.contains(&thread), "{event}\nwanted{thread}");
        assert_eq!(fields.contains(" backtrace="), captured, "{event}");
    }
}

#[test]
fn a_panic_in_a_supervised_task_names_its_task_by_its_span() {
    let log = logged_panics(|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .start_paused(true)
            .build()
            .expect("a runtime");
        let end = runtime.block_on(async {
            let mut supervisor = Supervisor::new();
            supervisor.spawn(READER, async |_stop: Stop| -> Result<(), BusGone> {
                panic!("boom")
            });
            supervisor.ended().await
        });
        assert_eq!(end.kind(), TaskEndKind::Panicked);
    });
    let panics: Vec<_> = log
        .lines()
        .filter(|line| line.contains(" a panic kind=panic"))
        .collect();
    assert_eq!(panics.len(), 1, "{log}");
    assert!(
        panics[0].contains(" ERROR task{name=\"reader\"}: skein_runtime::daemon: a panic "),
        "{log}"
    );
}

/// The main loop's error: an I/O error, "bus gone".
fn bus_gone() -> io::Error {
    io::Error::other("bus gone")
}

/// A drain in which `READER` failed.
fn failed_drain() -> Drained {
    Drained::Failed(NonEmpty::new(TaskEnd::Returned { task: READER }))
}

/// A drain after `READER`'s failure was seen before the stop, in which nothing else failed.
fn seen_before() -> Drained {
    Drained::SeenBefore {
        first: readers_failure(),
        drained: Vec::new(),
    }
}

#[test]
fn runs_own_errors_and_failures_print_as_their_labels_and_parse_back() {
    skein_common::testing::assert_text_forms::<RunFailure>(&["panic", "main-returned"]);
    skein_common::testing::assert_text_forms::<RunErrorKind>(&["runtime", "signals"]);
}
