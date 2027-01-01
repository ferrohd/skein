// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of systemd over D-Bus: unit names, states and job results read back, each job ending
//! with its own signal and saying why it failed, and each command within its bound, on paused time.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::SinkExt as _;
use futures::channel::{mpsc, oneshot};
use proptest::prelude::*;
use rstest::rstest;
use serde::Deserialize;
use skein_common::testing::{ms, secs};
use tokio::time::Instant;

use super::fixtures::WPA_SUPPLICANT_UNIT_JSON;
use super::testing::{limit, unit_name, within};
use super::*;

fn job_path(id: u32) -> OwnedObjectPath {
    OwnedObjectPath::try_from(format!("/org/freedesktop/systemd1/job/{id}")).expect("a path")
}

/// The reply of a call that asked for job `id`, there at once.
fn reply(id: u32) -> std::future::Ready<Result<OwnedObjectPath, SystemdError>> {
    std::future::ready(Ok(job_path(id)))
}

/// Sets its flag when dropped.
struct Dropped(Arc<AtomicBool>);

impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// `JobRemoved` signals of these jobs and results; `dropped` is set when the stream is dropped.
fn signals(
    ended: &[(u32, &str)],
    dropped: &Arc<AtomicBool>,
) -> impl Stream<Item = zbus::Result<(OwnedObjectPath, String)>> + use<> {
    let items: Vec<_> = ended
        .iter()
        .map(|&(id, result)| Ok((job_path(id), result.to_owned())))
        .collect();
    let flag = Dropped(Arc::clone(dropped));
    futures::stream::iter(items).map(move |item| {
        // Moves the flag into the closure, so it drops with the stream.
        let _ = &flag;
        item
    })
}

#[rstest]
#[case::its_own_among_others(vec![(41, "failed"), (42, "done"), (43, "failed")], Ok(()))]
#[case::only_anothers(vec![(41, "done")], Err("no-job-result"))]
#[case::none(vec![], Err("no-job-result"))]
#[tokio::test]
async fn a_job_ends_with_its_own_signal_whatever_the_others_say(
    #[case] ended: Vec<(u32, &str)>,
    #[case] expected: Result<(), &str>,
) {
    let dropped = Arc::new(AtomicBool::new(false));
    let outcome = job_ended(
        Job::Start,
        &unit_name("wmediumd.service"),
        reply(42),
        signals(&ended, &dropped),
        async || unreachable!("a job that is done needs no explanation"),
    )
    .await;
    assert_eq!(outcome.map_err(|e| e.kind()), expected);
    assert!(dropped.load(Ordering::SeqCst), "signals dropped");
}

/// `JobRemoved` signals as systemd sent them: (job ID, unit, result). Recorded on 2026-12-21 in a
/// NixOS VM of the flake's nixpkgs (systemd 262.2) with `busctl monitor --json=short`, while
/// `systemctl` started at once `rec-ok@1..3` (`Type=notify`, ready after a moment), `rec-fail`
/// (exits 1) and `rec-timeout` (never ready, `TimeoutStartSec=3`), as a run boots its
/// containers; then stopped `rec-ok@1..3` and `rec-ok@9`, which never ran, at once; then
/// stopped `rec-slow`, whose start was still pending. Jobs end out of order, among a job of
/// another unit (the instances' slice).
const RECORDED: &[(u32, &str, &str)] = &[
    (525, "system-rec\\x2dok.slice", "done"),
    (593, "rec-fail.service", "failed"),
    (524, "rec-ok@1.service", "done"),
    (591, "rec-ok@2.service", "done"),
    (592, "rec-ok@3.service", "done"),
    (594, "rec-timeout.service", "failed"),
    (599, "rec-ok@9.service", "done"),
    (596, "rec-ok@1.service", "done"),
    (597, "rec-ok@2.service", "done"),
    (598, "rec-ok@3.service", "done"),
    (600, "rec-slow.service", "canceled"),
    (666, "rec-slow.service", "done"),
];

/// The jobs and results of [`RECORDED`].
fn recorded() -> Vec<(u32, &'static str)> {
    RECORDED
        .iter()
        .map(|&(id, _unit, result)| (id, result))
        .collect()
}

#[rstest]
// What each job did, as `systemctl` reported it during the recording: a start that timed out
// fails its job, and the start a stop replaced is cancelled.
#[case::the_start_of_rec_ok_1(524, None)]
#[case::the_start_of_rec_ok_2(591, None)]
#[case::the_start_of_rec_ok_3(592, None)]
#[case::the_start_of_rec_fail(593, Some(JobResult::Failed))]
#[case::the_start_of_rec_timeout(594, Some(JobResult::Failed))]
#[case::the_stop_of_rec_ok_1(596, None)]
#[case::the_stop_of_rec_ok_9_which_never_ran(599, None)]
#[case::the_start_of_rec_slow(600, Some(JobResult::Canceled))]
#[case::the_stop_of_rec_slow(666, None)]
#[tokio::test]
async fn each_job_of_a_recorded_transcript_ends_with_its_own_signal(
    #[case] job: u32,
    #[case] expected: Option<JobResult>,
) {
    let outcome = job_ended(
        Job::Start,
        &unit_name("wmediumd.service"),
        reply(job),
        signals(&recorded(), &Arc::new(AtomicBool::new(false))),
        async || None,
    )
    .await;
    let ended = match outcome {
        Ok(()) => None,
        Err(SystemdError::Job { result, .. }) => Some(result),
        Err(other) => panic!("{other:?}"),
    };
    assert_eq!(ended, expected);
}

#[tokio::test]
async fn a_job_whose_signal_is_not_in_a_recorded_transcript_has_no_result() {
    // As when the bus closes first.
    let missing = job_ended(
        Job::Stop,
        &unit_name("wmediumd.service"),
        reply(595),
        signals(&recorded(), &Arc::new(AtomicBool::new(false))),
        async || None,
    )
    .await;
    assert_eq!(missing.map_err(|e| e.kind()), Err("no-job-result"));
}

#[tokio::test]
async fn a_failed_job_is_explained_only_once_its_signals_are_dropped() {
    let dropped = Arc::new(AtomicBool::new(false));
    let outcome = job_ended(
        Job::Stop,
        &unit_name("container@skein-3.service"),
        reply(7),
        signals(&[(7, "timeout"), (8, "done")], &dropped),
        async || {
            // While the signals live, zbus could not read this reply (`job_ended`).
            assert!(
                dropped.load(Ordering::SeqCst),
                "signals held while explaining"
            );
            Some(ServiceResult::Timeout)
        },
    )
    .await;
    let Err(SystemdError::Job {
        job,
        unit,
        result,
        unit_result,
    }) = outcome
    else {
        panic!("a timeout is not done: {outcome:?}");
    };
    assert_eq!(
        (job, unit, result, unit_result),
        (
            Job::Stop,
            unit_name("container@skein-3.service"),
            JobResult::Timeout,
            Some(ServiceResult::Timeout)
        )
    );
}

#[tokio::test]
async fn a_job_result_skein_systemd_does_not_know_is_a_failure_that_says_what_systemd_said() {
    let outcome = job_ended(
        Job::Start,
        &unit_name("wmediumd.service"),
        reply(9),
        signals(&[(9, "hibernated")], &Arc::new(AtomicBool::new(false))),
        async || Some(ServiceResult::ExitCode),
    )
    .await;
    let Err(error @ SystemdError::UnknownJobResult { .. }) = outcome else {
        panic!("an unknown result is not done: {outcome:?}");
    };
    assert_eq!(
        error.to_string(),
        "starting wmediumd.service: a job result skein-systemd does not know \
         (the service's result: exit-code)"
    );
    let source = std::error::Error::source(&error).map(ToString::to_string);
    assert_eq!(source.as_deref(), Some("unknown job result \"hibernated\""));
}

/// `JobRemoved` signals of these jobs and results, each `gap` after the one before (on tokio's
/// clock); `dropped` is set when the stream is dropped.
fn timed_signals(
    ended: &[(Duration, u32, &str)],
    dropped: &Arc<AtomicBool>,
) -> impl Stream<Item = zbus::Result<(OwnedObjectPath, String)>> + use<> {
    let items: Vec<_> = ended
        .iter()
        .map(|&(gap, id, result)| (gap, job_path(id), result.to_owned()))
        .collect();
    let flag = Dropped(Arc::clone(dropped));
    futures::stream::iter(items).then(move |(gap, job, result)| {
        // Moves the flag into the closure, so it drops with the stream.
        let _ = &flag;
        async move {
            tokio::time::sleep(gap).await;
            Ok((job, result))
        }
    })
}

/// Starts `wmediumd.service` with `call`, whose reply is the job's object, among `signals`, within
/// `bound`, a failure explained by `explanation` within the command's deadline, as
/// [`Systemd::start`] does.
async fn start_with(
    bound: Bound,
    call: impl Future<Output = Result<OwnedObjectPath, SystemdError>>,
    signals: impl Stream<Item = zbus::Result<(OwnedObjectPath, String)>>,
    explanation: impl Future<Output = Result<ServiceResult, SystemdError>>,
) -> Result<(), SystemdError> {
    let unit = unit_name("wmediumd.service");
    bounded(bound, Command::Start, &unit, |deadline| {
        job_ended(Job::Start, &unit, call, signals, async move || {
            explanation_by(deadline, explanation).await
        })
    })
    .await
}

/// Starts `wmediumd.service` as job `id` among `signals`, within `bound`, a failure explained by
/// `explanation` within the command's deadline, as [`Systemd::start`] does.
async fn start_explained(
    bound: Bound,
    id: u32,
    signals: impl Stream<Item = zbus::Result<(OwnedObjectPath, String)>>,
    explanation: impl Future<Output = Result<ServiceResult, SystemdError>>,
) -> Result<(), SystemdError> {
    start_with(bound, reply(id), signals, explanation).await
}

/// Starts `wmediumd.service` as job `id` among `signals`, within `bound`; systemd explains a
/// failure at once.
async fn start_within(
    bound: Bound,
    id: u32,
    signals: impl Stream<Item = zbus::Result<(OwnedObjectPath, String)>>,
) -> Result<(), SystemdError> {
    let explanation = std::future::ready(Ok(ServiceResult::ExitCode));
    start_explained(bound, id, signals, explanation).await
}

/// What a job's outcome is: `done`, another result, or the error's kind.
fn ended(outcome: Result<(), SystemdError>) -> Result<Option<JobResult>, &'static str> {
    match outcome {
        Ok(()) => Ok(None),
        Err(SystemdError::Job { result, .. }) => Ok(Some(result)),
        Err(other) => Err(other.kind()),
    }
}

/// The queue of one match rule's signals on a zbus connection (`DEFAULT_MAX_QUEUED`, zbus 6.11.1
/// `src/connection/mod.rs`).
const QUEUE: usize = 64;

/// What a fake bus's reader delivers, in order.
#[derive(Debug, Clone, Copy)]
enum Message {
    /// A `JobRemoved` signal of job `id` with its result, to every stream.
    Removed(u32, &'static str),
    /// The reply to command `n`'s call: the object of job `id`.
    Reply(usize, u32),
}

/// `count` `JobRemoved` signals of other jobs than the commands', which ended `done`.
fn burst(count: usize) -> impl Iterator<Item = Message> {
    (1000..).take(count).map(|id| Message::Removed(id, "done"))
}

/// One command's end of a fake bus: its call, which waits for its reply, and its stream of
/// `JobRemoved` signals, a queue of [`QUEUE`].
struct Subscription {
    call: oneshot::Receiver<OwnedObjectPath>,
    signals: mpsc::Receiver<zbus::Result<(OwnedObjectPath, String)>>,
}

impl Subscription {
    /// The call's reply, the job's object.
    async fn reply(
        call: oneshot::Receiver<OwnedObjectPath>,
    ) -> Result<OwnedObjectPath, SystemdError> {
        call.await
            .map_err(|e| SystemdError::Bus(zbus::Error::Failure(e.to_string())))
    }
}

/// A fake bus of `commands` subscriptions, whose reader delivers `messages` in order as zbus's
/// does: each signal to every stream, waiting for room in its queue before it reads on, so a reply
/// behind a full queue waits too (zbus 6.11.1, `Connection`).
fn bus(commands: usize, messages: Vec<Message>) -> (impl Future<Output = ()>, Vec<Subscription>) {
    let mut streams = Vec::new();
    let mut replies = Vec::new();
    let mut subscriptions = Vec::new();
    for _ in 0..commands {
        // futures' channel holds its buffer and one message per sender, so `QUEUE` in all.
        let (stream, signals) = mpsc::channel(QUEUE - 1);
        let (reply, call) = oneshot::channel();
        streams.push(stream);
        replies.push(Some(reply));
        subscriptions.push(Subscription { call, signals });
    }
    let reader = async move {
        for message in messages {
            match message {
                Message::Removed(id, result) => {
                    for stream in &mut streams {
                        // A stream dropped since takes no more signals, as zbus's: no error here.
                        let _closed = stream.send(Ok((job_path(id), result.to_owned()))).await;
                    }
                }
                Message::Reply(n, id) => {
                    let reply = replies[n].take().expect("one reply per call");
                    // A call given up takes no reply: no error here.
                    let _given_up = reply.send(job_path(id));
                }
            }
        }
    };
    (reader, subscriptions)
}

#[rstest]
#[case::its_signal_after_the_reply(
    burst(2 * QUEUE).chain([Message::Reply(0, 42), Message::Removed(42, "done")]).collect()
)]
#[case::its_signal_in_the_burst_before_the_reply(
    burst(QUEUE)
        .chain([Message::Removed(42, "done")])
        .chain(burst(QUEUE))
        .chain([Message::Reply(0, 42)])
        .collect()
)]
#[tokio::test(start_paused = true)]
async fn a_burst_of_signals_beyond_the_queue_during_the_call_lets_its_reply_through(
    #[case] messages: Vec<Message>,
) {
    let start = Instant::now();
    let (reader, mut subscriptions) = bus(1, messages);
    let Subscription { call, signals } = subscriptions.remove(0);
    let ((), outcome) = futures::join!(
        reader,
        start_with(
            within(secs(3.0)),
            Subscription::reply(call),
            signals,
            std::future::ready(Ok(ServiceResult::ExitCode)),
        )
    );
    assert_eq!(ended(outcome), Ok(None));
    assert_eq!(start.elapsed(), Duration::ZERO, "no wait for the bound");
}

#[tokio::test(start_paused = true)]
async fn commands_whose_calls_wait_behind_a_burst_each_end_with_their_own_jobs_result() {
    let start = Instant::now();
    let messages = burst(2 * QUEUE)
        .chain([
            Message::Reply(0, 42),
            Message::Reply(1, 43),
            Message::Removed(43, "failed"),
            Message::Removed(42, "done"),
        ])
        .collect();
    let (reader, subscriptions) = bus(2, messages);
    let [first, second]: [Subscription; 2] = subscriptions.try_into().ok().expect("two");
    let start_one = |Subscription { call, signals }| {
        start_with(
            within(secs(3.0)),
            Subscription::reply(call),
            signals,
            std::future::ready(Ok(ServiceResult::ExitCode)),
        )
    };
    let ((), first, second) = futures::join!(reader, start_one(first), start_one(second));
    assert_eq!(
        (ended(first), ended(second)),
        (Ok(None), Ok(Some(JobResult::Failed)))
    );
    assert_eq!(start.elapsed(), Duration::ZERO, "no wait for the bound");
}

#[rstest]
#[case::its_signal_before_the_end(vec![(41, "failed"), (42, "done")], Ok(None))]
#[case::without_its_signal(vec![(41, "done")], Err("no-job-result"))]
#[tokio::test(start_paused = true)]
async fn a_stream_that_ends_while_the_call_is_pending_leaves_the_call_to_finish(
    #[case] ended_before: Vec<(u32, &str)>,
    #[case] expected: Result<Option<JobResult>, &str>,
) {
    let start = Instant::now();
    let late_reply = async {
        tokio::time::sleep(secs(1.0)).await;
        Ok(job_path(42))
    };
    let outcome = start_with(
        within(secs(3.0)),
        late_reply,
        signals(&ended_before, &Arc::new(AtomicBool::new(false))),
        std::future::ready(Ok(ServiceResult::ExitCode)),
    )
    .await;
    assert_eq!(ended(outcome), expected);
    assert_eq!(start.elapsed(), secs(1.0));
}

#[tokio::test(start_paused = true)]
async fn a_call_that_never_replies_is_given_up_at_the_bound_with_its_signals() {
    let start = Instant::now();
    let dropped = Arc::new(AtomicBool::new(false));
    // Other jobs' signals every 100 ms for 10 s, read while the call is pending.
    let others: Vec<_> = (1000..1100).map(|id| (ms(100), id, "done")).collect();
    let outcome = start_with(
        within(secs(3.0)),
        futures::future::pending(),
        timed_signals(&others, &dropped),
        std::future::ready(Ok(ServiceResult::ExitCode)),
    )
    .await;
    assert_eq!(ended(outcome), Err("command-timeout"));
    assert_eq!(start.elapsed(), secs(3.0));
    assert!(dropped.load(Ordering::SeqCst), "its signals dropped");
}

#[test]
fn a_bound_is_longer_than_zero() {
    assert_eq!(Limit::new(Duration::ZERO), None);
    assert_eq!(Limit::new(ms(1)).map(Limit::get), Some(ms(1)));
    assert_eq!(within(ms(1)), Bound::Within(Limit(ms(1))));
}

#[tokio::test(start_paused = true)]
async fn a_job_whose_signal_never_comes_fails_at_its_bound() {
    let start = Instant::now();
    let outcome = start_within(within(secs(3.0)), 42, futures::stream::pending()).await;
    assert_eq!(start.elapsed(), secs(3.0));
    let Err(SystemdError::Timeout {
        command,
        unit,
        bound,
    }) = outcome
    else {
        panic!("no signal, no end: {outcome:?}");
    };
    assert_eq!(
        (command, unit, bound),
        (Command::Start, unit_name("wmediumd.service"), secs(3.0))
    );
}

#[rstest]
// The recorded transcript's signals one every 100 ms, so the last before the bound of 1.05 s is
// the tenth, the stop of rec-ok@3; a job ends with its signal, at 100 ms times its place.
#[case::the_start_of_rec_ok_1(524, Ok(None), ms(300))]
#[case::the_start_of_rec_fail(593, Ok(Some(JobResult::Failed)), ms(200))]
#[case::the_stop_of_rec_ok_3_the_last_before_the_bound(598, Ok(None), ms(1000))]
#[case::the_start_of_rec_slow_after_the_bound(600, Err("command-timeout"), ms(1050))]
#[case::the_stop_of_rec_slow_after_the_bound(666, Err("command-timeout"), ms(1050))]
#[tokio::test(start_paused = true)]
async fn each_job_of_a_recorded_transcript_ends_with_its_own_signal_or_at_the_bound(
    #[case] job: u32,
    #[case] expected: Result<Option<JobResult>, &str>,
    #[case] elapsed: Duration,
) {
    let spread: Vec<_> = recorded()
        .into_iter()
        .map(|(id, result)| (ms(100), id, result))
        .collect();
    let start = Instant::now();
    let outcome = start_within(
        within(ms(1050)),
        job,
        timed_signals(&spread, &Arc::new(AtomicBool::new(false))),
    )
    .await;
    assert_eq!(ended(outcome), expected);
    assert_eq!(start.elapsed(), elapsed);
}

#[rstest]
#[case::in_time(secs(1.5), Some(ServiceResult::ExitCode), secs(2.5))]
#[case::never(secs(3600.0), None, secs(3.0))]
#[tokio::test(start_paused = true)]
async fn a_failed_job_stays_failed_when_its_explanation_outlasts_the_bound(
    #[case] explained_after: Duration,
    #[case] expected: Option<ServiceResult>,
    #[case] elapsed: Duration,
) {
    let start = Instant::now();
    let outcome = start_explained(
        within(secs(3.0)),
        42,
        timed_signals(
            &[(secs(1.0), 42, "failed")],
            &Arc::new(AtomicBool::new(false)),
        ),
        async move {
            tokio::time::sleep(explained_after).await;
            Ok(ServiceResult::ExitCode)
        },
    )
    .await;
    let Err(SystemdError::Job {
        result,
        unit_result,
        ..
    }) = outcome
    else {
        panic!("systemd reported it failed: {outcome:?}");
    };
    assert_eq!((result, unit_result), (JobResult::Failed, expected));
    assert_eq!(start.elapsed(), elapsed);
}

#[tokio::test(start_paused = true)]
async fn a_job_given_up_drops_its_signals_and_its_late_one_ends_no_other_job() {
    let given_up = Arc::new(AtomicBool::new(false));
    let late = start_within(
        within(secs(3.0)),
        42,
        timed_signals(&[(secs(4.0), 42, "done")], &given_up),
    )
    .await;
    assert_eq!(late.map_err(|e| e.kind()), Err("command-timeout"));
    assert!(given_up.load(Ordering::SeqCst), "its signals dropped");
    // systemd ends job 42 after all; the next command's job is 43, which failed.
    let next = start_within(
        within(secs(3.0)),
        43,
        timed_signals(
            &[(secs(1.0), 42, "done"), (ms(500), 43, "failed")],
            &Arc::new(AtomicBool::new(false)),
        ),
    )
    .await;
    assert_eq!(ended(next), Ok(Some(JobResult::Failed)));
}

#[tokio::test(start_paused = true)]
async fn as_systemctl_a_job_waits_for_its_signal_however_late() {
    let start = Instant::now();
    let outcome = start_within(
        Bound::AsSystemctl,
        42,
        timed_signals(
            &[(secs(3600.0), 42, "done")],
            &Arc::new(AtomicBool::new(false)),
        ),
    )
    .await;
    assert_eq!(ended(outcome), Ok(None));
    assert_eq!(start.elapsed(), secs(3600.0));
}

/// What zbus returns for a call without its reply within the connection's method timeout.
fn call_timed_out() -> SystemdError {
    SystemdError::Bus(zbus::Error::InputOutput(Arc::new(io::Error::from(
        io::ErrorKind::TimedOut,
    ))))
}

#[rstest]
#[case::within_a_bound(within(secs(3.0)), secs(3.0))]
// sd_bus_set_method_call_timeout(3): "a predefined method call timeout of 25 seconds".
#[case::as_systemctl(Bound::AsSystemctl, secs(25.0))]
#[tokio::test(start_paused = true)]
async fn a_call_out_of_its_method_timeout_is_a_command_timeout(
    #[case] bound: Bound,
    #[case] waited: Duration,
) {
    assert_eq!(bound.method_timeout(), waited);
    let unit = unit_name("wpa_supplicant@mesh24.service");
    let outcome = bounded(bound, Command::State, &unit, |_| async {
        Err::<ActiveState, _>(call_timed_out())
    })
    .await;
    let Err(SystemdError::Timeout {
        command,
        unit: timed_out,
        bound,
    }) = outcome
    else {
        panic!("a call out of time: {outcome:?}");
    };
    assert_eq!((command, timed_out, bound), (Command::State, unit, waited));
}

#[rstest]
#[case::another_io_error(SystemdError::Bus(zbus::Error::InputOutput(Arc::new(
    io::Error::from(io::ErrorKind::ConnectionReset)
))))]
#[case::a_failure(SystemdError::Bus(zbus::Error::Failure("refused".to_owned())))]
#[tokio::test(start_paused = true)]
async fn a_bus_error_that_is_no_timeout_stays_a_bus_error(
    #[case] error: SystemdError,
    #[values(within(secs(3.0)), Bound::AsSystemctl)] bound: Bound,
) {
    let outcome = bounded(
        bound,
        Command::ResetFailed,
        &unit_name("wmediumd.service"),
        |_| async { Err::<(), _>(error) },
    )
    .await;
    assert_eq!(outcome.map_err(|e| e.kind()), Err("dbus"));
}

#[tokio::test(start_paused = true)]
async fn a_command_that_answers_before_its_bound_has_its_answer() {
    let start = Instant::now();
    let outcome = bounded(
        within(secs(3.0)),
        Command::State,
        &unit_name("wmediumd.service"),
        |_| async {
            tokio::time::sleep(ms(2999)).await;
            Ok(ActiveState::Active)
        },
    )
    .await;
    assert_eq!(outcome.ok(), Some(ActiveState::Active));
    assert_eq!(start.elapsed(), ms(2999));
}

#[test]
fn a_timeout_says_which_command_of_which_unit_and_how_long_it_waited() {
    // Every command, each text from a match without a `_` arm: a new variant does not compile here
    // until its text is pinned.
    for &command in Command::VARIANTS {
        let doing = match command {
            Command::Start => "starting",
            Command::Stop => "stopping",
            Command::State => "reading the state of",
            Command::ResetFailed => "resetting the failed state of",
        };
        let error = SystemdError::Timeout {
            command,
            unit: unit_name("wpa_supplicant@mesh24.service"),
            bound: ms(1500),
        };
        assert_eq!(
            (error.to_string(), error.kind()),
            (
                format!(
                    "{doing} wpa_supplicant@mesh24.service: no answer from systemd within 1500 ms"
                ),
                "command-timeout"
            ),
            "{command:?}"
        );
    }
}

#[rstest]
// systemd.unit(5)'s examples, and units this crate's consumers name.
#[case::a_plain_service("wmediumd.service")]
#[case::an_instance("container@skein-254.service")]
#[case::an_instance_of_the_man_page("getty@tty3.service")]
#[case::dots_in_the_prefix("dbus-org.freedesktop.network1.service")]
#[case::an_escaped_path("dev-sda.device")]
#[case::the_root_mount("-.mount")]
#[case::a_target("default.target")]
#[case::a_scope("init.scope")]
#[case::an_escape_of_a_recorded_transcript("system-rec\\x2dok.slice")]
#[case::colons_and_underscores("a:b_c.timer")]
fn names_systemd_loads_are_unit_names(#[case] name: &str) {
    let parsed: UnitName = name.parse().expect("a unit name");
    assert_eq!(
        (parsed.as_str(), parsed.to_string()),
        (name, name.to_owned())
    );
    assert_eq!(UnitName::try_from(name.to_owned()), Ok(parsed));
}

#[rstest]
#[case::empty("", UnitNameProblem::NoType)]
#[case::without_a_type("wmediumd", UnitNameProblem::NoType)]
#[case::with_an_unknown_type(
    "wmediumd.conf",
    UnitNameProblem::UnknownType(UnknownName::of::<UnitType>("conf"))
)]
#[case::with_a_type_of_the_wrong_case(
    "wmediumd.Service",
    UnitNameProblem::UnknownType(UnknownName::of::<UnitType>("Service"))
)]
#[case::a_type_alone(".service", UnitNameProblem::Empty)]
#[case::a_template("container@.service", UnitNameProblem::Template)]
#[case::an_instance_of_no_template("@skein-7.service", UnitNameProblem::Empty)]
#[case::a_second_at("container@skein@7.service", UnitNameProblem::Character('@'))]
#[case::a_space("wpa supplicant.service", UnitNameProblem::Character(' '))]
#[case::a_slash("dev/sda.device", UnitNameProblem::Character('/'))]
#[case::a_letter_beyond_ascii("nœud.service", UnitNameProblem::Character('œ'))]
fn text_systemd_refuses_is_no_unit_name(#[case] name: &str, #[case] problem: UnitNameProblem) {
    let error = name.parse::<UnitName>().expect_err("not a unit name");
    assert_eq!(error.problem, problem);
    assert_eq!(UnitName::try_from(name.to_owned()), Err(error));
}

#[test]
fn a_unit_name_has_at_most_255_characters() {
    let longest = format!("{}.service", "a".repeat(247));
    assert_eq!(unit_name(&longest).as_str().len(), 255);
    let longer = format!("a{longest}");
    let problem = longer.parse::<UnitName>().map_err(|e| e.problem);
    assert_eq!(problem, Err(UnitNameProblem::TooLong(256)));
}

#[test]
fn a_name_that_is_no_unit_name_says_which_and_why() {
    let error = "wmediumd.conf"
        .parse::<UnitName>()
        .expect_err("not a unit name");
    let mut chain = vec![error.to_string()];
    let mut source = std::error::Error::source(&error);
    while let Some(cause) = source {
        chain.push(cause.to_string());
        source = cause.source();
    }
    assert_eq!(
        chain,
        [
            "\"wmediumd.conf\" is not a unit name",
            "the type suffix",
            "unknown unit type \"conf\"",
        ]
    );
}

#[test]
fn every_unit_type_reads_back_from_systemds_name_and_names_units() {
    skein_common::testing::assert_text_forms::<UnitType>(&[
        "service",
        "socket",
        "device",
        "mount",
        "automount",
        "swap",
        "target",
        "path",
        "timer",
        "slice",
        "scope",
    ]);
    for unit_type in UnitType::VARIANTS {
        let name = format!("skein.{unit_type}");
        assert_eq!(unit_name(&name).as_str(), name);
    }
}

#[test]
fn every_job_result_reads_back_from_systemds_name() {
    skein_common::testing::assert_text_forms::<JobResult>(&[
        "done",
        "canceled",
        "timeout",
        "failed",
        "dependency",
        "skipped",
        "invalid",
        "assert",
        "unsupported",
        "collected",
        "once",
        "frozen",
        "concurrency",
    ]);
}

#[test]
fn every_state_reads_back_from_systemds_name_and_only_stopped_ones_are_not_running() {
    skein_common::testing::assert_text_forms::<ActiveState>(&[
        "active",
        "reloading",
        "inactive",
        "failed",
        "activating",
        "deactivating",
        "maintenance",
        "refreshing",
    ]);
    let stopped: Vec<ActiveState> = ActiveState::VARIANTS
        .iter()
        .copied()
        .filter(|s| !s.is_running())
        .collect();
    assert_eq!(stopped, [ActiveState::Inactive, ActiveState::Failed]);
    assert_eq!(
        "dead".parse::<ActiveState>().map_err(|e| e.to_string()),
        Err("unknown active state \"dead\"".to_owned())
    );
}

#[test]
fn a_failed_job_says_what_failed_and_why_the_service_stopped() {
    let error = SystemdError::Job {
        job: Job::Start,
        unit: unit_name("wmediumd.service"),
        result: JobResult::Failed,
        unit_result: Some(ServiceResult::ExitCode),
    };
    assert_eq!(
        error.to_string(),
        "starting wmediumd.service: job failed (the service's result: exit-code)"
    );
}

#[test]
fn a_job_without_a_result_says_what_it_was_doing_to_which_unit() {
    // Every job, each text from a match without a `_` arm: a new variant does not compile here
    // until its text is pinned.
    for &job in Job::VARIANTS {
        let doing = match job {
            Job::Start => "starting",
            Job::Stop => "stopping",
        };
        for name in ["wmediumd.service", "container@skein-7.service"] {
            let error = SystemdError::NoJobResult {
                job,
                unit: unit_name(name),
            };
            assert_eq!(
                error.to_string(),
                format!("{doing} {name}: no result from systemd"),
                "{job:?} {name}"
            );
        }
    }
}

#[test]
fn every_service_result_reads_back_from_systemds_name() {
    skein_common::testing::assert_text_forms::<ServiceResult>(&[
        "success",
        "resources",
        "protocol",
        "timeout",
        "exit-code",
        "signal",
        "core-dump",
        "watchdog",
        "start-limit-hit",
        "oom-kill",
        "exec-condition",
    ]);
}

#[rstest]
#[case::it_exited_when_asked(ServiceResult::Success)]
#[case::its_exec_condition_skipped_it(ServiceResult::ExecCondition)]
fn a_dead_service_stopped_cleanly(#[case] result: ServiceResult) {
    assert_eq!(Stopped::from(result), Stopped::Clean);
}

#[rstest]
#[case::killed_at_its_stop_timeout(ServiceResult::Timeout)]
#[case::its_exit_status(ServiceResult::ExitCode)]
#[case::a_signal_other_than_its_stop_signal(ServiceResult::Signal)]
#[case::the_oom_killer(ServiceResult::OomKill)]
fn a_failed_service_did_not_stop_cleanly(#[case] result: ServiceResult) {
    let Stopped::Unclean(failure) = Stopped::from(result) else {
        panic!("{result} leaves the service failed");
    };
    assert_eq!(failure.result(), result);
}

#[rstest]
#[case::a_service("wpa_supplicant@mesh24.service", UnitType::Service)]
#[case::a_scope("session-1.scope", UnitType::Scope)]
fn a_unit_name_keeps_the_type_its_check_read(#[case] name: &str, #[case] unit_type: UnitType) {
    assert_eq!(unit_name(name).unit_type, unit_type);
}

#[test]
fn a_limit_is_longer_than_zero_and_ordered_by_its_time() {
    assert_eq!(Limit::try_from(Duration::ZERO), Err(ZeroLimit));
    assert_eq!(Limit::try_from(ms(200)), Ok(limit(ms(200))));
    assert!(limit(ms(100)) < limit(ms(200)));
}

#[rstest]
#[case::the_measured_stop_pinned_for_its_result(
    Duration::from_micros(76_700),
    Some(limit(ms(200)))
)]
#[case::the_same_stop_measured_again(Duration::from_micros(58_200), Some(limit(ms(200))))]
#[case::the_stop_that_read_a_reloaded_unit(Duration::from_micros(78_900), Some(limit(ms(200))))]
#[case::the_stop_before_it_read_its_result(Duration::from_micros(55_200), Some(limit(ms(200))))]
#[case::the_first_measurement(Duration::from_micros(54_400), Some(limit(ms(200))))]
#[case::a_millisecond(ms(1), Some(limit(ms(100))))]
#[case::an_exact_multiple_stays(ms(50), Some(limit(ms(100))))]
#[case::a_nanosecond_past_it(Duration::from_nanos(50_000_001), Some(limit(ms(200))))]
#[case::the_longest_below_the_ping_interval(ms(2_450), Some(limit(ms(4_900))))]
#[case::one_that_reaches_it(ms(2_451), None)]
#[case::the_longest_duration_there_is(Duration::MAX, None)]
#[case::nothing_measured(Duration::ZERO, None)]
fn the_bound_is_twice_the_longest_command_rounded_up_to_the_next_100_ms(
    #[case] longest: Duration,
    #[case] bound: Option<Limit>,
) {
    assert_eq!(bound_from(longest), bound);
}

#[test]
fn radiods_command_bound_is_200_ms_as_07_section_8_1_says() {
    assert_eq!(COMMAND_BOUND, limit(ms(200)));
}

proptest! {
    #[test]
    fn a_bound_covers_twice_the_longest_job_by_less_than_one_step(
        nanos in 1..=2_450_000_000_u64,
    ) {
        let longest = Duration::from_nanos(nanos);
        let twice = longest.checked_mul(2).expect("at most 4.9 s");
        let Some(bound) = bound_from(longest).map(Limit::get) else {
            panic!("{longest:?}: twice it, rounded up, is below 5 s")
        };
        prop_assert!(bound >= twice, "{bound:?} < {twice:?}");
        let next_step = twice.checked_add(BOUND_STEP).expect("at most 5 s");
        prop_assert!(bound < next_step, "{bound:?} >= {twice:?} + 100 ms");
        prop_assert!(bound.as_nanos().is_multiple_of(BOUND_STEP.as_nanos()), "{bound:?}");
    }

    #[test]
    fn no_bound_reaches_the_watchdogs_ping_interval(nanos in 2_450_000_001..=u64::MAX / 2) {
        prop_assert_eq!(bound_from(Duration::from_nanos(nanos)), None);
    }
}

/// `radios.nix`'s timeouts of the `wpa_supplicant@` units, as
/// `nix/checks/rust-fixtures/fixtures.nix` copies them from the reference node; a field it adds or
/// renames fails the test instead of going unchecked.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "PascalCase")]
struct UnitTimeouts {
    timeout_stop_sec: String,
    job_timeout_sec: String,
}

/// Why [`whole_milliseconds`] refuses a timeout.
#[derive(Debug, PartialEq, Eq)]
enum TimeoutRefused {
    /// Not the form `radios.nix` writes.
    NotWholeMilliseconds,
    /// Zero, which turns the timeout off (systemd.service(5), systemd.unit(5)).
    Zero(ZeroLimit),
}

/// A timeout in the one form `radios.nix` writes, whole milliseconds (`200ms`), as a [`Limit`].
/// systemd.time(7) reads more (`1.5s`, `1min 30s`, a bare number of seconds), and jiff's friendly
/// format reads forms systemd does not (`1 hour ago`), so the test refuses every other form rather
/// than reading one as systemd would not.
fn whole_milliseconds(text: &str) -> Result<Limit, TimeoutRefused> {
    let Some(digits) = text.strip_suffix("ms") else {
        return Err(TimeoutRefused::NotWholeMilliseconds);
    };
    // `u64::from_str` takes a leading `+`, which radios.nix does not write.
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(TimeoutRefused::NotWholeMilliseconds);
    }
    let Ok(ms) = digits.parse() else {
        return Err(TimeoutRefused::NotWholeMilliseconds);
    };
    Limit::try_from(Duration::from_millis(ms)).map_err(TimeoutRefused::Zero)
}

#[rstest]
#[case::whole_milliseconds("200ms", Ok(limit(ms(200))))]
#[case::zero("0ms", Err(TimeoutRefused::Zero(ZeroLimit)))]
#[case::seconds("1s", Err(TimeoutRefused::NotWholeMilliseconds))]
#[case::a_bare_number_of_seconds("200", Err(TimeoutRefused::NotWholeMilliseconds))]
#[case::a_fraction("1.5ms", Err(TimeoutRefused::NotWholeMilliseconds))]
#[case::a_sign("+5ms", Err(TimeoutRefused::NotWholeMilliseconds))]
#[case::no_number("ms", Err(TimeoutRefused::NotWholeMilliseconds))]
fn the_fixtures_timeouts_are_read_in_whole_milliseconds_alone(
    #[case] text: &str,
    #[case] read: Result<Limit, TimeoutRefused>,
) {
    assert_eq!(whole_milliseconds(text), read);
}

fn stop_timeout(unit: &UnitTimeouts) -> &str {
    &unit.timeout_stop_sec
}

fn job_timeout(unit: &UnitTimeouts) -> &str {
    &unit.job_timeout_sec
}

#[rstest]
#[case::the_stop_timeout(stop_timeout)]
#[case::the_job_timeout(job_timeout)]
fn the_wpa_supplicant_units_end_what_radiod_stopped_waiting_for_within_its_bound(
    #[case] setting: fn(&UnitTimeouts) -> &str,
) {
    let unit: UnitTimeouts =
        serde_json::from_str(WPA_SUPPLICANT_UNIT_JSON).expect("the fixture's two timeouts");
    let text = setting(&unit);
    let timeout = whole_milliseconds(text).unwrap_or_else(|refused| panic!("{text}: {refused:?}"));
    assert!(
        timeout <= COMMAND_BOUND,
        "{text}, above radiod's command bound {:?}",
        COMMAND_BOUND.get()
    );
}

/// Calls of a pinned command, in their order.
type Calls = std::cell::RefCell<Vec<&'static str>>;

/// A command's step that, once polled, records `name` and comes to `outcome`.
#[expect(
    clippy::unused_async,
    reason = "a future, so it records when the command reaches it, not when the command is built"
)]
async fn step<T>(
    calls: &Calls,
    name: &'static str,
    outcome: Result<T, SystemdError>,
) -> Result<T, SystemdError> {
    calls.borrow_mut().push(name);
    outcome
}

/// A command's failure of its own, with its kind.
fn failed() -> SystemdError {
    SystemdError::NoJobResult {
        job: Job::Stop,
        unit: unit_name("wpa_supplicant@mesh24.service"),
    }
}

#[tokio::test]
async fn a_pinned_stop_drops_its_reference_after_its_read() {
    let calls = Calls::default();
    let outcome = pinned(
        step(&calls, "ref", Ok(())),
        step(&calls, "stop and read", Ok(Stopped::Clean)),
        async || step(&calls, "unref", Ok(())).await,
    )
    .await;
    assert!(matches!(outcome, Ok(Stopped::Clean)), "{outcome:?}");
    assert_eq!(*calls.borrow(), ["ref", "stop and read", "unref"]);
}

#[rstest]
#[case::the_unref_succeeds(Ok(()))]
#[case::the_unref_fails_too(Err(failed()))]
#[tokio::test]
async fn a_failed_stop_drops_its_reference_and_reports_its_own_error(
    #[case] unref: Result<(), SystemdError>,
) {
    let calls = Calls::default();
    let outcome: Result<Stopped, SystemdError> = pinned(
        step(&calls, "ref", Ok(())),
        step(
            &calls,
            "stop and read",
            Err(SystemdError::UnknownServiceResult {
                unit: unit_name("wpa_supplicant@mesh24.service"),
                source: UnknownName::of::<ServiceResult>("hibernated"),
            }),
        ),
        async || step(&calls, "unref", unref).await,
    )
    .await;
    assert!(
        matches!(outcome, Err(SystemdError::UnknownServiceResult { .. })),
        "{outcome:?}"
    );
    assert_eq!(*calls.borrow(), ["ref", "stop and read", "unref"]);
}

#[rstest]
#[case::a_stop_that_succeeded_and_an_unsent_unref(Ok(Stopped::Clean), Err(failed()))]
#[case::a_stop_that_succeeded_and_a_sent_unref(Ok(Stopped::Clean), Ok(()))]
#[case::a_failed_stop_and_an_unsent_unref(Err(failed()), Err(failed()))]
#[tokio::test]
async fn a_stop_keeps_its_outcome_whatever_its_unref(
    #[case] stop: Result<Stopped, SystemdError>,
    #[case] unref: Result<(), SystemdError>,
) {
    let calls = Calls::default();
    let expected = stop
        .as_ref()
        .map(|&stopped| stopped)
        .map_err(SystemdError::kind);
    let outcome = pinned(
        step(&calls, "ref", Ok(())),
        step(&calls, "stop and read", stop),
        async || step(&calls, "unref", unref).await,
    )
    .await;
    assert_eq!(
        outcome
            .as_ref()
            .map(|&stopped| stopped)
            .map_err(SystemdError::kind),
        expected
    );
    assert_eq!(*calls.borrow(), ["ref", "stop and read", "unref"]);
}

#[tokio::test]
async fn a_refused_reference_stops_nothing() {
    let calls = Calls::default();
    let outcome: Result<Stopped, SystemdError> = pinned(
        step(&calls, "ref", Err(failed())),
        step(&calls, "stop and read", Ok(Stopped::Clean)),
        async || step(&calls, "unref", Ok(())).await,
    )
    .await;
    assert!(
        matches!(outcome, Err(SystemdError::NoJobResult { .. })),
        "{outcome:?}"
    );
    assert_eq!(*calls.borrow(), ["ref"]);
}

#[tokio::test(start_paused = true)]
async fn a_stop_that_outlasts_its_bound_keeps_its_reference_until_the_client_leaves() {
    let calls = Calls::default();
    let unit = unit_name("wpa_supplicant@mesh24.service");
    let outcome = bounded(within(ms(200)), Command::Stop, &unit, |_| {
        pinned(
            step(&calls, "ref", Ok(())),
            async {
                tokio::time::sleep(secs(1.0)).await;
                step(&calls, "stop and read", Ok(Stopped::Clean)).await
            },
            async || step(&calls, "unref", Ok(())).await,
        )
    })
    .await;
    assert!(
        matches!(outcome, Err(SystemdError::Timeout { .. })),
        "{outcome:?}"
    );
    // The command was dropped at its deadline, the reference held: systemd drops it when the
    // client leaves the bus (`Systemd::stop`).
    assert_eq!(*calls.borrow(), ["ref"]);
}
