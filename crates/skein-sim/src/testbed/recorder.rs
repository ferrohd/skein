// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What records a run (ADR-110, ADR-111): its traffic and its metrics, each on a thread of its own.
//! A run starts its recorders at its t = 0, ends if one fails, and stops them before it removes the
//! testbed, whose namespaces their sockets are in. The EUDs' announcer (ADR-132) runs as one, on
//! the run's runtime: it records nothing, but starts, runs and stops as they do. Two recorders
//! together are one: started in order, the first stopped again if the second cannot start; stopped
//! both, whatever either does.
//!
//! [`Threaded`] runs a recorder's work on a thread of its own, with a runtime of its own, so a busy
//! recorder never delays the links' updates or the events, and joins it and its files' writer when
//! it stops. [`ByKind`] counts the problems a recorder logs instead of failing on.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::future::{self, Future};
use std::io;
use std::mem;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::thread::JoinHandle;

use thiserror::Error;
use tokio::runtime::Runtime;
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard, WaitForCancellationFutureOwned};
use tracing::{Instrument as _, Span, error, warn};

use super::csv::{CsvError, Writer};
use super::events::PlayError;

/// Something that records a run from its t = 0.
pub(crate) trait Recorder {
    /// The recorder once started.
    type Recording: Recording + Send;

    /// Starts recording from `start`, the run's t = 0.
    fn start(
        &mut self,
        start: Instant,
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

    async fn start(&mut self, start: Instant) -> Result<Self::Recording, PlayError> {
        let first = self.0.start(start).await?;
        match self.1.start(start).await {
            Ok(second) => Ok((first, second)),
            Err(failed) => {
                log_unreported(first.stop().await);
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
                log_unreported(also);
                Err(failed)
            }
        }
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
    /// Waiting for the threads failed.
    #[error("waiting for a recorder's threads")]
    Task(#[source] tokio::task::JoinError),
}

impl ThreadFailure {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Spawn(_) => "thread",
            Self::Runtime(_) => "runtime",
            Self::Task(_) => "task",
        }
    }
}

/// A recorder's error: its work's own, its thread's, or its files' writer's.
pub(crate) trait WorkError: From<ThreadFailure> + From<CsvError> + Send + 'static {
    /// Whether the work failed only because its files' writer went away, whose own error then says
    /// why.
    fn is_writer_gone(&self) -> bool;
}

/// A recorder's work on a thread of its own, with a runtime of its own, and its files' writer.
/// What a wait for its failure learnt stays here, so a wait cancelled loses nothing.
#[derive(Debug)]
pub(crate) struct Threaded<E> {
    work: Work<E>,
    threads: Threads,
}

/// Where a recorder's work is; it only moves forward.
#[derive(Debug)]
enum Work<E> {
    /// It runs as a task of the recorder's runtime until `stop` is cancelled, or dropped; `task`
    /// brings how it ended. Once `task` completed, there is nothing left to stop.
    Running {
        stop: DropGuard,
        task: tokio::task::JoinHandle<Result<(), E>>,
    },
    /// Its files' writer went away: the writer's own error says why, which the threads' join
    /// gives, else this one.
    WriterGone(E),
    /// It ended, and has nothing to say but what the threads' join does: it ended without failing,
    /// or its failure was reported.
    Done,
}

/// Where a recorder's threads are, the work's and its files' writer's; it only moves forward.
#[derive(Debug)]
enum Threads {
    /// They run, not yet joined.
    Running(JoinHandle<()>, Writer),
    /// They are joined on a blocking task, which ends with the writer's result.
    Joining(tokio::task::JoinHandle<Result<(), CsvError>>),
    /// They were joined, and the result returned.
    Joined,
}

/// A recorder's runtime on its way to its thread. Dropped before it arrives, as when the thread
/// cannot start, it is shut down without waiting: tokio panics on a runtime dropped in async code.
struct Moved(Option<Runtime>);

impl Moved {
    /// Drives the runtime until `ended` is cancelled, then drops it on this thread, which waits for
    /// its blocking tasks.
    fn run(mut self, ended: &CancellationToken) {
        if let Some(runtime) = self.0.take() {
            runtime.block_on(ended.cancelled());
        }
    }
}

impl Drop for Moved {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

impl<E: WorkError> Threaded<E> {
    /// Runs the future `work` makes on a thread named `name` until it is stopped; the work returns
    /// only if it fails, and is dropped when stopped. `writer` writes its files, and ends once the
    /// work's rows' sink is dropped.
    pub(super) fn spawn<W, F>(name: &str, writer: Writer, work: W) -> Result<Self, ThreadFailure>
    where
        W: FnOnce() -> F,
        F: Future<Output = E> + Send + 'static,
    {
        Self::spawn_until(name, writer, move |stop| {
            let work = work();
            async move {
                tokio::select! {
                    biased;
                    () = stop => Ok(()),
                    failed = work => Err(failed),
                }
            }
        })
    }

    /// Runs the future `work` makes on a thread named `name`: the work ends by itself once its
    /// [`Stop`] completes, after it finished what it had, or when it fails. `writer` writes its
    /// files, and ends once the work's rows' sink is dropped. The work runs in the current span, so
    /// what it logs names the run's phase.
    pub(super) fn spawn_until<W, F>(
        name: &str,
        writer: Writer,
        work: W,
    ) -> Result<Self, ThreadFailure>
    where
        W: FnOnce(Stop) -> F,
        F: Future<Output = Result<(), E>> + Send + 'static,
    {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(ThreadFailure::Runtime)?;
        let stop = CancellationToken::new();
        let ended = CancellationToken::new();
        let work = work(Stop(Box::pin(stop.clone().cancelled_owned()))).instrument(Span::current());
        let task = runtime.spawn({
            let ended = ended.clone().drop_guard();
            async move {
                // Dropped with the work, whether it ended, panicked or was cancelled.
                let _ended = ended;
                work.await
            }
        });
        let moved = Moved(Some(runtime));
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || moved.run(&ended))
            .map_err(ThreadFailure::Spawn)?;
        Ok(Self {
            work: Work::Running {
                stop: stop.drop_guard(),
                task,
            },
            threads: Threads::Running(thread, writer),
        })
    }

    /// Completes only if the work fails or panics, with why; it may be waited for again.
    /// Cancel-safe: each await leaves what it waits for in `self` (the work's task, the threads'
    /// join in its task), and what it learnt is stored before the next, so a wait cancelled leaves
    /// the failure to the next wait or to [`Self::stop_work`].
    pub(super) async fn work_failed(&mut self) -> E {
        loop {
            match &mut self.work {
                Work::Running { task, .. } => {
                    let ended = task.await;
                    // Stored before anything else is awaited.
                    match Work::ended(ended) {
                        Ok(work) => self.work = work,
                        Err(failed) => {
                            self.work = Work::Done;
                            return failed;
                        }
                    }
                }
                Work::WriterGone(_) => {
                    let joined = self.threads.join().await;
                    if let Err(failed) = mem::replace(&mut self.work, Work::Done).reported(joined) {
                        return failed;
                    }
                }
                // Only a failure ends the work before it is stopped, and it is reported once.
                Work::Done => return future::pending().await,
            }
        }
    }

    /// Stops the work and waits until its files are written.
    pub(super) async fn stop_work(self) -> Result<(), E> {
        let Self { work, mut threads } = self;
        let work = match work {
            Work::Running { stop, task } => {
                drop(stop);
                match Work::ended(task.await) {
                    Ok(work) => work,
                    Err(failed) => {
                        // Its files are still written, but the work's own error says why it failed.
                        drop(threads.join::<E>().await);
                        return Err(failed);
                    }
                }
            }
            ended @ (Work::WriterGone(_) | Work::Done) => ended,
        };
        let joined = threads.join().await;
        work.reported(joined)
    }
}

impl<E: WorkError> Work<E> {
    /// The work once its task gave `ended`: the work's result, or the task's failure, which says
    /// why itself (a panic). A failure that says why itself is returned (`Err`), with nothing left
    /// for the join to explain.
    fn ended(ended: Result<Result<(), E>, tokio::task::JoinError>) -> Result<Self, E> {
        match ended {
            Ok(Ok(())) => Ok(Self::Done),
            Ok(Err(gone)) if gone.is_writer_gone() => Ok(Self::WriterGone(gone)),
            Ok(Err(failed)) => Err(failed),
            Err(task) => Err(E::from(ThreadFailure::Task(task))),
        }
    }

    /// What the work reports once its threads' join returned `joined`: the join's error, which
    /// says why the writer went away; failing that, a writer gone is the work's own error. Work
    /// that is done, or still runs, reports what the join does.
    fn reported(self, joined: Result<(), E>) -> Result<(), E> {
        match self {
            Self::WriterGone(gone) => joined.and(Err(gone)),
            Self::Done | Self::Running { .. } => joined,
        }
    }
}

impl Threads {
    /// Waits until both threads have ended, and the writer's result. Cancel-safe: the join's task
    /// stays in `self` until it completes, so a later call resumes it; a call after it completed
    /// returns `Ok`, its result having been returned.
    async fn join<E: WorkError>(&mut self) -> Result<(), E> {
        loop {
            match self {
                Self::Running(..) => *self = mem::replace(self, Self::Joined).joining(),
                Self::Joining(joining) => {
                    let joined = joining.await;
                    *self = Self::Joined;
                    return joined
                        .map_err(|e| E::from(ThreadFailure::Task(e)))?
                        .map_err(E::from);
                }
                Self::Joined => return Ok(()),
            }
        }
    }

    /// The threads, their join started on a blocking task if it was not yet.
    fn joining(self) -> Self {
        match self {
            Self::Running(work, writer) => Self::Joining(tokio::task::spawn_blocking(move || {
                work.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
                writer.join()
            })),
            started @ (Self::Joining(_) | Self::Joined) => started,
        }
    }
}

impl<E> Recording for Threaded<E>
where
    E: WorkError,
    PlayError: From<E>,
{
    async fn failed(&mut self) -> PlayError {
        self.work_failed().await.into()
    }

    async fn stop(self) -> Result<(), PlayError> {
        self.stop_work().await.map_err(PlayError::from)
    }
}

/// Completes once its recorder is told to stop, or the recorder is gone.
#[derive(Debug)]
pub(crate) struct Stop(Pin<Box<WaitForCancellationFutureOwned>>);

impl Stop {
    /// A stop and the token that triggers it: for the tests.
    #[cfg(test)]
    pub(super) fn channel() -> (CancellationToken, Self) {
        let tell = CancellationToken::new();
        (tell.clone(), Self(Box::pin(tell.cancelled_owned())))
    }
}

impl Future for Stop {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        self.0.as_mut().poll(cx)
    }
}

/// A problem a recorder counts instead of failing: a dump that failed, a record it cannot read.
pub(super) trait Counted: std::error::Error + 'static {
    /// What the log line says of them.
    const LOGGED_AS: &'static str;

    /// Stable, low-cardinality label: what they are counted by.
    fn kind(&self) -> &'static str;
}

/// A recorder's problems by kind since they were last logged, each kind with its count and its
/// last problem, and the ticks since (ADR-111 item 7, ADR-112 item 7). They are logged every
/// `every` ticks, once a minute, and what is left when the counts go, so a recorder that stops or
/// fails keeps none of them back.
#[derive(Debug)]
pub(super) struct ByKind<E: Counted> {
    kinds: BTreeMap<&'static str, (u64, E)>,
    ticks: u32,
    every: u32,
}

impl<E: Counted> ByKind<E> {
    /// No problems yet, to be logged every `every` ticks.
    pub(super) const fn new(every: u32) -> Self {
        Self {
            kinds: BTreeMap::new(),
            ticks: 0,
            every,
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
        self.kinds
            .iter()
            .map(|(&kind, &(count, _))| (kind, count))
            .collect()
    }

    /// The ticks since the problems were last logged: for the tests.
    #[cfg(test)]
    pub(super) const fn ticks(&self) -> u32 {
        self.ticks
    }

    fn log(&mut self) {
        for (kind, (count, last)) in std::mem::take(&mut self.kinds) {
            let error: &(dyn std::error::Error + 'static) = &last;
            warn!(%kind, count, error, "{}", E::LOGGED_AS);
        }
        self.ticks = 0;
    }
}

impl<E: Counted> Extend<E> for ByKind<E> {
    fn extend<I: IntoIterator<Item = E>>(&mut self, problems: I) {
        for problem in problems {
            self.add(problem);
        }
    }
}

impl<E: Counted> Drop for ByKind<E> {
    fn drop(&mut self) {
        self.log();
    }
}

/// Logs a failure that another one, reported instead, came before.
fn log_unreported(stopped: Result<(), PlayError>) {
    if let Err(failed) = stopped {
        let source: &(dyn std::error::Error + 'static) = &failed;
        error!(
            error = source,
            kind = failed.kind(),
            "a recorder failed too"
        );
    }
}

#[cfg(test)]
mod tests;
