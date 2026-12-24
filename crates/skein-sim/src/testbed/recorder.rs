// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What records a run (ADR-110, ADR-111): its traffic and its metrics, each on a thread of its own.
//! A run starts its recorders at its t = 0, ends if one fails, and stops them before it removes the
//! testbed, whose namespaces their sockets are in. Two recorders together are one: started in
//! order, the first stopped again if the second cannot start; stopped both, whatever either does.
//!
//! [`Threaded`] runs a recorder's work on a thread of its own, with a runtime of its own, so a busy
//! recorder never delays the links' updates or the events, and joins it and its files' writer when
//! it stops. [`ByKind`] counts the problems a recorder logs instead of failing on.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::future::{self, Future};
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::thread::JoinHandle;

use thiserror::Error;
use tokio::sync::oneshot;
use tokio::time::Instant;
use tracing::{Instrument as _, Span, debug, error, warn};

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
    /// Completes only if the recording fails, with why; it may be waited for again.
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
#[derive(Debug)]
pub(crate) struct Threaded<E> {
    stop: Option<oneshot::Sender<()>>,
    /// The work's result, until it is taken.
    finished: Option<oneshot::Receiver<Result<(), E>>>,
    threads: Option<(JoinHandle<()>, Writer)>,
}

impl<E: WorkError> Threaded<E> {
    /// Runs the future `work` makes on a thread named `name` until it is stopped; the work returns
    /// only if it fails, and is dropped when stopped. `writer` writes its files, and ends once the
    /// work's rows' sink is dropped.
    pub(super) fn spawn<W, F>(name: &str, writer: Writer, work: W) -> Result<Self, ThreadFailure>
    where
        W: FnOnce() -> F + Send + 'static,
        F: Future<Output = E>,
    {
        Self::spawn_until(name, writer, move |stop| async move {
            tokio::select! {
                biased;
                () = stop => Ok(()),
                failed = work() => Err(failed),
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
        W: FnOnce(Stop) -> F + Send + 'static,
        F: Future<Output = Result<(), E>>,
    {
        let (stop, stopped) = oneshot::channel::<()>();
        let (done, finished) = oneshot::channel();
        let span = Span::current();
        let thread = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let ran = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|e| E::from(ThreadFailure::Runtime(e)))
                    .and_then(|runtime| runtime.block_on(work(Stop(stopped)).instrument(span)));
                // Nobody waits only if the run is gone already.
                drop(done.send(ran));
            })
            .map_err(ThreadFailure::Spawn)?;
        Ok(Self {
            stop: Some(stop),
            finished: Some(finished),
            threads: Some((thread, writer)),
        })
    }

    /// Waits until both threads have ended, and the writer's result.
    async fn join(&mut self) -> Result<(), E> {
        let Some((work, writer)) = self.threads.take() else {
            return Ok(());
        };
        tokio::task::spawn_blocking(move || {
            work.join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            writer.join()
        })
        .await
        .map_err(|e| E::from(ThreadFailure::Task(e)))?
        .map_err(E::from)
    }

    /// Completes only if the work fails or its thread panics, with why; it may be waited for
    /// again.
    pub(super) async fn work_failed(&mut self) -> E {
        let Some(finished) = self.finished.as_mut() else {
            return future::pending().await;
        };
        let ran = finished.await;
        self.finished = None;
        let error = match ran {
            Ok(Err(error)) => error,
            // Only a failure ends the work before it is stopped.
            Ok(Ok(())) => return future::pending().await,
            // The thread ended without the work's result: it panicked, which joining it reports
            // as `ThreadFailure::Task`.
            Err(_panicked) => {
                return match self.join().await {
                    Err(error) => error,
                    Ok(()) => future::pending().await,
                };
            }
        };
        if error.is_writer_gone() {
            // The writer failed first: its own error says why.
            return self.join().await.err().unwrap_or(error);
        }
        error
    }

    /// Stops the work and waits until its files are written.
    pub(super) async fn stop_work(mut self) -> Result<(), E> {
        if let Some(stop) = self.stop.take()
            && stop.send(()).is_err()
        {
            debug!("a recorder's thread had ended on a failure");
        }
        let ran = match self.finished.take() {
            Some(finished) => finished.await.unwrap_or(Ok(())),
            None => Ok(()),
        };
        let written = self.join().await;
        match ran {
            Ok(()) => written,
            Err(error) if error.is_writer_gone() => written,
            Err(error) => Err(error),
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
pub(crate) struct Stop(oneshot::Receiver<()>);

impl Stop {
    /// A stop and the sender that triggers it: for the tests.
    #[cfg(test)]
    pub(super) fn channel() -> (oneshot::Sender<()>, Self) {
        let (tell, told) = oneshot::channel();
        (tell, Self(told))
    }
}

impl Future for Stop {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        // A sender dropped without a word is a recorder gone: stop too.
        Pin::new(&mut self.0).poll(cx).map(|_told_or_gone| ())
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
