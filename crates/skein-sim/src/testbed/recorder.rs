// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What records a run (ADR-110, ADR-111): its traffic and its metrics, each on a thread of its own.
//! A run starts its recorders at its t = 0, ends if one fails, and stops them before it removes the
//! testbed, whose namespaces their sockets are in. The EUDs' announcer (ADR-132) runs as one, on
//! the run's runtime: it records nothing, but starts, runs and stops as they do. Two recorders
//! together are one: started in order, the first stopped again if the second cannot start; stopped
//! both, whatever either does.
//!
//! [`Threaded`] runs a recorder's work on a thread of its own, with a runtime of its own (ADR-157
//! item 3), so a busy recorder never delays the links' updates or the events, and waits for it and
//! its files' writer when it stops; a [`ThreadedRecorder`] is started so. [`RecorderError`] is why
//! one fails: its work's own error, or one every recorder shares. [`ByKind`] counts the problems a
//! recorder logs instead of failing on, and logs them; [`Tally`] counts them for a loop that logs
//! them itself.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::future::{self, Future};
use std::io;

use thiserror::Error;
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};
use tracing::{Instrument as _, Span, error, warn};

use super::csv::{CsvError, Writer, WriterGone};
use super::events::PlayError;
use super::ports::Entrances;
use crate::as_dyn_error;

/// Something that records a run from its t = 0.
pub(crate) trait Recorder {
    /// The recorder once started.
    type Recording: Recording + Send;

    /// Starts recording from `start`, the run's t = 0, in the testbed's namespaces, which it enters
    /// through `entrances`.
    fn start(
        &mut self,
        start: Instant,
        entrances: &Entrances,
    ) -> impl Future<Output = Result<Self::Recording, PlayError>> + Send;
}

/// A recorder that started.
pub(crate) trait Recording {
    /// Completes only if the recording fails, with why; it may be waited for again. Cancel-safe: a
    /// wait cancelled, as a `select!` cancels it, leaves the failure to the next wait or to
    /// [`Self::stop`].
    fn failed(&mut self) -> impl Future<Output = PlayError> + Send;

    /// Stops recording and waits until what was recorded is written.
    fn stop(self) -> impl Future<Output = Result<(), PlayError>> + Send;
}

impl<A, B> Recorder for (A, B)
where
    A: Recorder + Send,
    B: Recorder + Send,
{
    type Recording = (A::Recording, B::Recording);

    async fn start(
        &mut self,
        start: Instant,
        entrances: &Entrances,
    ) -> Result<Self::Recording, PlayError> {
        let first = self.0.start(start, entrances).await?;
        match self.1.start(start, entrances).await {
            Ok(second) => Ok((first, second)),
            Err(failed) => {
                log_unreported(first.stop().await, ALSO_FAILED);
                Err(failed)
            }
        }
    }
}

impl<A, B> Recording for (A, B)
where
    A: Recording + Send,
    B: Recording + Send,
{
    async fn failed(&mut self) -> PlayError {
        let (first, second) = self;
        // Either's wait is cancel-safe: the one cancelled keeps a failure it had begun to report,
        // for its next wait or its stop.
        tokio::select! {
            failed = first.failed() => failed,
            failed = second.failed() => failed,
        }
    }

    async fn stop(self) -> Result<(), PlayError> {
        let (first, second) = self;
        let stopped = first.stop().await;
        let also = second.stop().await;
        match stopped {
            Ok(()) => also,
            Err(failed) => {
                log_unreported(also, ALSO_FAILED);
                Err(failed)
            }
        }
    }
}

/// A recorder whose work runs on a thread of its own, as a [`Threaded`]: its [`Recorder::start`]
/// spawns it.
pub(crate) trait ThreadedRecorder {
    /// Its work's own error.
    type Error: WorkError;

    /// Makes the recorder's files and spawns its work, which records from `start`, the run's t = 0,
    /// in the namespaces of `entrances`.
    fn spawn(
        &self,
        start: Instant,
        entrances: &Entrances,
    ) -> Result<Threaded<Self::Error>, RecorderError<Self::Error>>;
}

impl<T> Recorder for T
where
    T: ThreadedRecorder,
    PlayError: From<RecorderError<T::Error>>,
{
    type Recording = Threaded<T::Error>;

    fn start(
        &mut self,
        start: Instant,
        entrances: &Entrances,
    ) -> impl Future<Output = Result<Self::Recording, PlayError>> + Send {
        future::ready(self.spawn(start, entrances).map_err(PlayError::from))
    }
}

/// Why a recorder's thread failed, whatever its work.
#[derive(Debug, Error)]
pub enum ThreadFailure {
    /// The thread could not start.
    #[error("starting a recorder's thread")]
    Spawn(#[source] io::Error),
    /// Its runtime could not be built.
    #[error("building a recorder's runtime")]
    Runtime(#[source] io::Error),
    /// Its work panicked, or waiting for its threads failed: the task's error says which.
    #[error("waiting for a recorder's threads")]
    Task(#[source] tokio::task::JoinError),
}

impl ThreadFailure {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Spawn(_) => "thread",
            Self::Runtime(_) => "runtime",
            Self::Task(_) => "task",
        }
    }
}

/// A recorder's work's own error, which [`RecorderError::Work`] holds.
pub(crate) trait WorkError: std::error::Error + Send + 'static {
    /// Stable, low-cardinality label for logs and metrics.
    fn kind(&self) -> &'static str;
}

/// Why a recorder failed: its work's own error `W`, or one every recorder shares.
#[derive(Debug, Error)]
pub enum RecorderError<W> {
    /// The work failed, and says why.
    #[error(transparent)]
    Work(W),
    /// The rows' writer stopped; its own error, once known, replaces this.
    #[error("the rows' writer stopped")]
    WriterGone,
    /// The rows could not be written.
    #[error("writing the rows")]
    Rows(#[from] CsvError),
    /// The recorder's thread failed.
    #[error("the recorder's thread")]
    Thread(#[from] ThreadFailure),
}

impl<W: WorkError> From<W> for RecorderError<W> {
    fn from(failed: W) -> Self {
        Self::Work(failed)
    }
}

impl<W> From<WriterGone> for RecorderError<W> {
    fn from(WriterGone: WriterGone) -> Self {
        Self::WriterGone
    }
}

impl<W> RecorderError<W> {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet: the run labels
    /// a recorder's failure with [`PlayError::kind`].
    #[cfg(test)]
    #[must_use]
    pub(crate) fn kind(&self) -> &'static str
    where
        W: WorkError,
    {
        match self {
            Self::Work(e) => e.kind(),
            Self::WriterGone => "rows-writer-gone",
            Self::Rows(e) => e.kind(),
            Self::Thread(e) => e.kind(),
        }
    }
}

/// A recorder's work on a thread of its own, with a runtime of its own (ADR-157 item 3), and its
/// files' writer. What a wait for its failure learnt stays here, so a wait cancelled loses nothing.
#[derive(Debug)]
pub(crate) struct Threaded<W> {
    /// Dropped, it stops the work: at the stop, or with the recorder.
    stop: DropGuard,
    work: Work<W>,
    /// The recorder's thread and its files' writer, joined from the start on a blocking task of the
    /// runtime the recorder was started from, which ends with the writer's result; `None` once
    /// that was returned. A blocking task stops a paused clock from advancing by itself (tokio's
    /// test-util, `runtime/blocking/schedule.rs`): a test on a paused `current_thread` runtime that
    /// waits for its time while a `Threaded` runs hangs instead of failing.
    threads: Option<JoinHandle<Result<(), CsvError>>>,
}

/// Where a recorder's work is; it only moves forward.
#[derive(Debug)]
enum Work<W> {
    /// It runs as a task of the recorder's runtime, which ends with how it ended.
    Running(JoinHandle<Result<(), RecorderError<W>>>),
    /// Its files' writer went away: the writer's own error says why, which the threads' join
    /// gives.
    WriterGone,
    /// It ended, and has nothing to say but what the threads' join does: it ended without failing,
    /// or its failure was reported.
    Done,
}

impl<W: WorkError> Threaded<W> {
    /// Runs `work` on a thread named `name` until it is stopped; the work returns only if it fails,
    /// and is dropped when stopped. `writer` writes its files, and ends once the work's rows' sink
    /// is dropped.
    pub(super) fn spawn(
        name: &str,
        writer: Writer,
        work: impl Future<Output = RecorderError<W>> + Send + 'static,
    ) -> Result<Self, ThreadFailure> {
        Self::spawn_until(name, writer, |stop| async move {
            tokio::select! {
                biased;
                () = stop.cancelled() => Ok(()),
                failed = work => Err(failed),
            }
        })
    }

    /// Runs the future `work` makes on a thread named `name`: the work ends by itself once the
    /// token it is given is cancelled, after it finished what it had, or when it fails. `writer`
    /// writes its files, and ends once the work's rows' sink is dropped. The work runs in the
    /// current span, so what it logs names the run's phase; the threads are joined on a blocking
    /// task of the current runtime.
    pub(super) fn spawn_until<F>(
        name: &str,
        writer: Writer,
        work: impl FnOnce(CancellationToken) -> F,
    ) -> Result<Self, ThreadFailure>
    where
        F: Future<Output = Result<(), RecorderError<W>>> + Send + 'static,
    {
        let stop = CancellationToken::new();
        let work = work(stop.clone()).instrument(Span::current());
        let stop = stop.drop_guard();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(ThreadFailure::Runtime)?;
        // Cancelled as the task's future goes, whether the work ended, failed or panicked: the
        // thread runs the runtime until then.
        let ended = CancellationToken::new();
        let task = runtime.spawn({
            let ended = ended.clone().drop_guard();
            async move {
                let _ended = ended;
                work.await
            }
        });
        let runtime = Moving(Some(runtime));
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || runtime.run_until(&ended))
            .map_err(ThreadFailure::Spawn)?;
        let threads = tokio::task::spawn_blocking(move || {
            thread
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            writer.join()
        });
        Ok(Self {
            stop,
            work: Work::Running(task),
            threads: Some(threads),
        })
    }

    /// Completes only if the work fails or panics, with why; it may be waited for again.
    /// Cancel-safe: each await is of a `JoinHandle`, which keeps its task's output when the wait
    /// is cancelled (ADR-157, *Findings*), and what it learnt is stored before the next, so a wait
    /// cancelled leaves the failure to the next wait or to [`Self::stop_work`].
    pub(super) async fn work_failed(&mut self) -> RecorderError<W> {
        if let Work::Running(task) = &mut self.work {
            let ended = task
                .await
                .unwrap_or_else(|failed| Err(ThreadFailure::Task(failed).into()));
            // Stored before anything else is awaited.
            self.work = Work::Done;
            match ended {
                Ok(()) => {}
                Err(RecorderError::WriterGone) => self.work = Work::WriterGone,
                Err(
                    failed @ (RecorderError::Work(_)
                    | RecorderError::Rows(_)
                    | RecorderError::Thread(_)),
                ) => return failed,
            }
        }
        if matches!(self.work, Work::WriterGone) {
            let joined = join(&mut self.threads).await;
            self.work = Work::Done;
            return writer_gone(joined);
        }
        // Only a failure ends the work before it is stopped, and it is reported once.
        future::pending().await
    }

    /// Stops the work and waits until its files are written.
    pub(super) async fn stop_work(self) -> Result<(), RecorderError<W>> {
        let Self {
            stop,
            work,
            mut threads,
        } = self;
        // Dropped, the guard stops the work.
        drop(stop);
        let ended = match work {
            Work::Running(task) => task
                .await
                .unwrap_or_else(|failed| Err(ThreadFailure::Task(failed).into())),
            Work::WriterGone => Err(RecorderError::WriterGone),
            Work::Done => Ok(()),
        };
        let joined = join(&mut threads).await;
        match ended {
            Ok(()) => joined,
            Err(RecorderError::WriterGone) => Err(writer_gone(joined)),
            // Its files are written, but its own failure, or its panic, says why it failed.
            Err(
                failed @ (RecorderError::Work(_)
                | RecorderError::Rows(_)
                | RecorderError::Thread(_)),
            ) => Err(failed),
        }
    }
}

/// Waits until a recorder's thread and its files' writer have ended, and the writer's result.
/// Cancel-safe: the join's handle stays in `threads` until it completes, so a later call resumes
/// it; a call after it completed returns `Ok`, its result having been returned.
async fn join<W>(
    threads: &mut Option<JoinHandle<Result<(), CsvError>>>,
) -> Result<(), RecorderError<W>> {
    let Some(joining) = threads else {
        return Ok(());
    };
    let joined = joining.await;
    *threads = None;
    joined
        .map_err(ThreadFailure::Task)?
        .map_err(RecorderError::Rows)
}

/// Why a work whose files' writer went away failed, once its threads' join returned `joined`: the
/// writer's own error, which the join gives, else [`RecorderError::WriterGone`].
fn writer_gone<W>(joined: Result<(), RecorderError<W>>) -> RecorderError<W> {
    joined.err().unwrap_or(RecorderError::WriterGone)
}

impl<W> Recording for Threaded<W>
where
    W: WorkError,
    PlayError: From<RecorderError<W>>,
{
    async fn failed(&mut self) -> PlayError {
        self.work_failed().await.into()
    }

    async fn stop(self) -> Result<(), PlayError> {
        self.stop_work().await.map_err(PlayError::from)
    }
}

/// A recorder's runtime on its way to its thread. Dropped before it gets there, as when the thread
/// cannot start, it is shut down in the background: tokio panics on a runtime dropped in async
/// code (ADR-157 item 4).
#[derive(Debug)]
struct Moving(Option<Runtime>);

impl Moving {
    /// Runs the runtime on this thread until `ended` is cancelled, then drops it here, which waits
    /// for its blocking tasks.
    fn run_until(mut self, ended: &CancellationToken) {
        if let Some(runtime) = self.0.take() {
            runtime.block_on(ended.cancelled());
        }
    }
}

impl Drop for Moving {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// A problem a recorder counts instead of failing: a dump that failed, a record it cannot read.
pub(super) trait Counted: std::error::Error + 'static {
    /// What the log line says of them.
    const LOGGED_AS: &'static str;

    /// Stable, low-cardinality label: what they are counted by.
    fn kind(&self) -> &'static str;
}

/// A recorder's problems by kind, each kind with its count and its last problem (ADR-111 item 7,
/// ADR-112 item 7): what [`ByKind`] counts between its logs, and what a recorder's pure part hands
/// its loop to log ([`super::airtime`]). It logs nothing by itself: [`Self::log`] does.
#[derive(Debug)]
#[must_use = "problems counted are to be logged"]
pub(super) struct Tally<E: Counted> {
    kinds: BTreeMap<&'static str, (u64, E)>,
}

impl<E: Counted> Tally<E> {
    /// No problems yet.
    pub(super) const fn new() -> Self {
        Self {
            kinds: BTreeMap::new(),
        }
    }

    /// Counts `problem` under its kind, as the last one of it.
    pub(super) fn add(&mut self, problem: E) {
        match self.kinds.entry(problem.kind()) {
            Entry::Vacant(first) => {
                first.insert((1, problem));
            }
            Entry::Occupied(mut more) => {
                let (count, last) = more.get_mut();
                *count = count.saturating_add(1);
                *last = problem;
            }
        }
    }

    /// The problems counted, which leave none here.
    pub(super) fn take(&mut self) -> Self {
        std::mem::take(self)
    }

    /// Each kind's count, by kind: for the tests.
    #[cfg(test)]
    pub(super) fn counts(&self) -> Vec<(&'static str, u64)> {
        self.kinds
            .iter()
            .map(|(&kind, &(count, _))| (kind, count))
            .collect()
    }

    /// Logs each kind with its count and its last problem.
    pub(super) fn log(self) {
        for (kind, (count, last)) in self.kinds {
            warn!(%kind, count, error = as_dyn_error(&last), "{}", E::LOGGED_AS);
        }
    }
}

impl<E: Counted> Default for Tally<E> {
    fn default() -> Self {
        Self::new()
    }
}

impl<E: Counted> Extend<E> for Tally<E> {
    fn extend<I: IntoIterator<Item = E>>(&mut self, problems: I) {
        for problem in problems {
            self.add(problem);
        }
    }
}

/// A recorder's problems by kind since they were last logged ([`Tally`]), and the ticks since.
/// They are logged every `every` ticks, once a minute, and what is left when the counts go, so a
/// recorder that stops or fails keeps none of them back.
#[derive(Debug)]
pub(super) struct ByKind<E: Counted> {
    tally: Tally<E>,
    ticks: u32,
    every: u32,
}

impl<E: Counted> ByKind<E> {
    /// No problems yet, to be logged every `every` ticks.
    pub(super) const fn new(every: u32) -> Self {
        Self {
            tally: Tally::new(),
            ticks: 0,
            every,
        }
    }

    /// Counts `problem` under its kind, as the last one of it.
    pub(super) fn add(&mut self, problem: E) {
        self.tally.add(problem);
    }

    /// One more tick: after `every`, the problems are logged.
    pub(super) fn tick(&mut self) {
        self.ticks = self.ticks.saturating_add(1);
        if self.ticks >= self.every {
            self.log();
        }
    }

    /// Each kind's count, by kind: for the tests.
    #[cfg(test)]
    pub(super) fn counts(&self) -> Vec<(&'static str, u64)> {
        self.tally.counts()
    }

    /// The ticks since the problems were last logged: for the tests.
    #[cfg(test)]
    pub(super) const fn ticks(&self) -> u32 {
        self.ticks
    }

    fn log(&mut self) {
        self.tally.take().log();
        self.ticks = 0;
    }
}

impl<E: Counted> Extend<E> for ByKind<E> {
    fn extend<I: IntoIterator<Item = E>>(&mut self, problems: I) {
        self.tally.extend(problems);
    }
}

impl<E: Counted> Drop for ByKind<E> {
    fn drop(&mut self) {
        self.log();
    }
}

/// What the log says of a recorder's failure that the other's, reported instead, came before.
const ALSO_FAILED: &str = "a recorder failed too";

/// Logs `stopped`'s failure, if it failed, with `message`, its kind and its sources: another one,
/// reported instead, came before it.
pub(super) fn log_unreported(stopped: Result<(), PlayError>, message: &str) {
    if let Err(failed) = stopped {
        error!(
            error = as_dyn_error(&failed),
            kind = failed.kind(),
            "{message}"
        );
    }
}

#[cfg(test)]
mod tests;
