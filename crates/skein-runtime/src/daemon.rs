// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! [`run`]: a daemon's process, from its logging to its exit status, around its main loop; and
//! [`Daemon`], what the main loop holds of it (ADR-175 item 5, ADR-192 item 1, ADR-206).

use std::backtrace::{Backtrace, BacktraceStatus};
use std::error::Error;
use std::future::Future;
use std::io;
use std::iter;
use std::panic::PanicHookInfo;
use std::pin::pin;
use std::process::ExitCode;
use std::thread;

use skein_common::error::{ErrorChain, HasKind, is_kind};
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::runtime::Builder;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::Instant;
use tracing::{error, info, warn};

use crate::log::{self, Logging};
use crate::notify::{Notice, Notifier, NotifyError, SdNotify};
use crate::task::PanicMessage;
use crate::watchdog::{Pinged, Watchdog, WatchdogTimeout};
use crate::{Drained, Stop, Supervisor, TaskEnd};

/// What a daemon's main loop holds: its supervised tasks, its stop and its watchdog. The loop owns
/// it, and only the loop pings (ADR-175 item 5, ADR-192 item 1).
#[derive(Debug)]
pub struct Daemon<N: Notifier = SdNotify> {
    supervisor: Supervisor,
    watchdog: Watchdog<N>,
}

impl<N: Notifier> Daemon<N> {
    /// A daemon with no task yet, whose watchdog of `timeout` wants its first ping at `now`.
    pub(crate) fn new(notifier: N, timeout: WatchdogTimeout, now: Instant) -> Self {
        Self {
            supervisor: Supervisor::new(),
            watchdog: Watchdog::new(notifier, timeout, now),
        }
    }

    /// The daemon's stop: requested by SIGTERM or SIGINT, at which the main loop returns.
    #[must_use]
    pub fn stop(&self) -> Stop {
        self.supervisor.stop()
    }

    /// The daemon's supervised tasks: the main loop spawns them, and waits for an end of one
    /// (`ended()`), its failure.
    pub const fn supervisor(&mut self) -> &mut Supervisor {
        &mut self.supervisor
    }

    /// When the watchdog wants its next ping; none without a watchdog.
    #[must_use]
    pub const fn next_ping(&self) -> Option<Instant> {
        self.watchdog.next_due()
    }

    /// Pings the watchdog at `now` if every task still runs: from the main loop when the ping is
    /// due and before each command it runs (ADR-192 item 1). A ping that cannot be sent is logged
    /// and is [`Pinged::Unsent`], which the loop ignores: systemd's watchdog restarts the daemon
    /// if the pings stay unsent.
    ///
    /// # Errors
    /// The [`TaskEnd`] of the first task that ended, as no ping is sent then: the daemon's
    /// failure.
    pub fn ping(&mut self, now: Instant) -> Result<Pinged, TaskEnd> {
        let healthy = self.supervisor.healthy()?;
        Ok(self.watchdog.ping(healthy, now))
    }

    /// Tells the service manager the daemon has started (`READY=1`): once its configuration is
    /// loaded and its socket bound. Nothing once the stop is requested, as the daemon is stopping:
    /// [`Readied`] says which.
    ///
    /// # Errors
    /// [`NotifyError`] if the notice could not be sent.
    pub fn ready(&self) -> Result<Readied, NotifyError> {
        if self.supervisor.stop().is_requested() {
            return Ok(Readied::Stopping);
        }
        self.watchdog.notifier().notify(Notice::Ready)?;
        Ok(Readied::Sent)
    }
}

/// What [`Daemon::ready`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Readied {
    /// `READY=1` was sent.
    Sent,
    /// Nothing was sent: the stop is requested, and the daemon is stopping, which `STOPPING=1`
    /// says.
    Stopping,
}

/// Runs a daemon's process around its main loop `main` (ADR-206):
/// - its logs go to the journal (stderr without it), INFO and above unless `RUST_LOG` says
///   otherwise (ADR-218), and a panic is logged at error level with its payload, location and
///   thread, its task's span and, with `RUST_BACKTRACE` set, its backtrace;
/// - one `current_thread` runtime runs it;
/// - SIGTERM or SIGINT sends `STOPPING=1` and requests the stop, at which `main` returns;
/// - then every supervised task is drained, and the runtime dropped.
///
/// `main` sends `READY=1` once started ([`Daemon::ready`]), pings the watchdog
/// ([`Daemon::ping`]) and returns at the stop, or with its error once a task has ended
/// (`Supervisor::ended`). The exit status is a success only for a stop by a signal whose drain was
/// clean: any other end restarts the daemon (`Restart=always`). A panic in `main` unwinds out of
/// the runtime, exit status 101.
pub fn run<M, E>(main: M) -> ExitCode
where
    M: AsyncFnOnce(&mut Daemon) -> Result<(), E>,
    E: HasKind + 'static,
{
    match log::init() {
        Logging::Journald | Logging::Kept => {}
        Logging::Stderr(error) => {
            warn!(kind = %error.kind(), error = %ErrorChain(&error), "no journal: logging to stderr");
        }
    }
    std::panic::set_hook(Box::new(log_panic));
    let runtime = match Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(source) => return RunError::Runtime(source).logged(),
    };
    let outcome = runtime.block_on(async {
        let signal = stop_signal().map_err(RunError::Signals)?;
        let timeout = WatchdogTimeout::from_env();
        Ok::<_, RunError>(supervise(SdNotify::new(), timeout, signal, main).await)
    });
    // In sync code, once `block_on` has returned (ADR-157 item 4).
    drop(runtime);
    match outcome {
        Ok(outcome) => outcome.logged().into(),
        Err(error) => error.logged(),
    }
}

/// Why `run` could not start the main loop.
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(RunErrorKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`RunError`]: its label in the log."
)]
enum RunError {
    /// The runtime could not be built.
    #[error("building the runtime")]
    #[strum_discriminants(strum(to_string = "runtime"))]
    Runtime(#[source] io::Error),
    /// SIGTERM and SIGINT could not be listened to.
    #[error("listening to the stop signals")]
    #[strum_discriminants(strum(to_string = "signals"))]
    Signals(#[source] io::Error),
}

impl TextForm for RunErrorKind {
    const WHAT: &'static str = "run error";
}

impl HasKind for RunError {
    type Kind = RunErrorKind;

    fn kind(&self) -> RunErrorKind {
        self.into()
    }
}

impl RunError {
    /// Logs the error with its kind, and gives the exit status: a failure.
    fn logged(&self) -> ExitCode {
        error!(kind = %self.kind(), error = %ErrorChain(self), "the daemon cannot run");
        ExitCode::FAILURE
    }
}

/// What `run` logs at error level that is no error value: its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum RunFailure {
    /// A panic, in any thread: the hook logs it before the thread unwinds.
    #[strum(to_string = "panic")]
    Panic,
    /// The main loop returned before the stop ([`MainEnd::ReturnedBeforeTheStop`]).
    #[strum(to_string = "main-returned")]
    MainReturned,
}

impl TextForm for RunFailure {
    const WHAT: &'static str = "run failure";
}

const _: () = is_kind::<RunFailure>();

/// Logs a panic at error level, in any thread, before it unwinds: its payload, its location, its
/// thread and the stack to it, as fields of their own (`F_PAYLOAD`, `F_LOCATION`, `F_THREAD`,
/// `F_THREAD_ID`, `F_BACKTRACE` in the journal), which a query can select, and a fixed message. The
/// event's own code location is this hook's, so the panic's is a field.
///
/// The thread tells `run`'s from a thread a daemon starts itself (ADR-157 item 3), not one task
/// from another: every supervised task runs on the one `current_thread` runtime, the main thread
/// (ADR-206). A task's panic names its task through its span, `task{name=…}`, which the event is
/// in (`SPAN_NAME=task`, `F_NAME` in the journal).
///
/// The backtrace follows std's rule: captured only with `RUST_BACKTRACE` (or `RUST_LIB_BACKTRACE`)
/// set, a unit's drop-in as for `RUST_LOG`; the field is left out otherwise. A release build has
/// no line tables, so a backtrace names the functions only.
fn log_panic(panic: &PanicHookInfo<'_>) {
    let thread = thread::current();
    let backtrace = Backtrace::capture();
    let captured = (backtrace.status() == BacktraceStatus::Captured).then_some(&backtrace);
    error!(
        kind = %RunFailure::Panic,
        payload = panic.payload_as_str().unwrap_or(PanicMessage::NOT_TEXT),
        location = panic.location().map(tracing::field::display),
        thread = thread.name().unwrap_or("<unnamed>"),
        thread_id = ?thread.id(),
        backtrace = captured.map(tracing::field::display),
        "a panic"
    );
}

/// Completes at the first SIGTERM or SIGINT. Listening to them keeps a later one from killing the
/// process during the drain, which systemd's `TimeoutStopSec` bounds.
fn stop_signal() -> io::Result<impl Future<Output = ()>> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}

/// Runs `main` until it returns, `signal` requesting the stop with `STOPPING=1`, then drains the
/// supervised tasks, and says how the daemon ended: [`run`]'s life of a daemon, on this runtime
/// with any notifier, for a daemon's loop tests too (`testing::supervise`).
pub(crate) async fn supervise<N, M, E>(
    notifier: N,
    timeout: WatchdogTimeout,
    signal: impl Future<Output = ()>,
    main: M,
) -> Outcome<E>
where
    N: Notifier + Clone,
    M: AsyncFnOnce(&mut Daemon<N>) -> Result<(), E>,
{
    if let Some(interval) = timeout.interval() {
        info!(
            interval_ms = interval.as_millis(),
            "pinging the watchdog every half of WatchdogSec"
        );
    } else {
        info!("no watchdog");
    }
    let mut daemon = Daemon::new(notifier.clone(), timeout, Instant::now());
    let stop = daemon.stop();
    let returned = {
        let mut main = pin!(main(&mut daemon));
        let mut signal = pin!(signal);
        loop {
            tokio::select! {
                biased;
                returned = &mut main => break returned,
                () = &mut signal, if !stop.is_requested() => {
                    stopping(&notifier);
                    stop.request();
                }
            }
        }
    };
    let main = match returned {
        Ok(()) if stop.is_requested() => MainEnd::Stopped,
        Ok(()) => MainEnd::ReturnedBeforeTheStop,
        Err(error) => MainEnd::Failed(error),
    };
    if !stop.is_requested() {
        stopping(&notifier);
    }
    let Daemon { supervisor, .. } = daemon;
    Outcome {
        main,
        drained: supervisor.shut_down().await,
    }
}

/// Tells the service manager the daemon is stopping (`STOPPING=1`); a notice that fails is logged,
/// as the stop goes on.
fn stopping(notifier: &impl Notifier) {
    if let Err(error) = notifier.notify(Notice::Stopping) {
        warn!(kind = %error.kind(), error = %ErrorChain(&error), "no STOPPING=1");
    }
}

/// How a daemon's life ended: its main loop, and the drain (`testing::supervise` returns it to a
/// main loop's tests).
#[derive(Debug)]
pub struct Outcome<E> {
    /// How its main loop ended.
    pub main: MainEnd<E>,
    /// How the drain of its tasks ended.
    pub drained: Drained,
}

/// How the main loop ended.
#[derive(Debug)]
pub enum MainEnd<E> {
    /// It returned at the stop.
    Stopped,
    /// It returned with its error.
    Failed(E),
    /// It returned before the stop, which is a failure as a task's end is.
    ReturnedBeforeTheStop,
}

/// A process's exit status: [`ExitCode`]'s two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    /// A success: stopped by a signal, with a clean drain.
    Success,
    /// A failure, which restarts the daemon (`Restart=always`).
    Failure,
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        match exit {
            Exit::Success => Self::SUCCESS,
            Exit::Failure => Self::FAILURE,
        }
    }
}

impl<E> Outcome<E> {
    /// The exit status: a success only for a stop whose drain was clean.
    #[must_use]
    pub const fn exit(&self) -> Exit {
        match (&self.main, &self.drained) {
            (MainEnd::Stopped, Drained::Clean) => Exit::Success,
            (MainEnd::Stopped, Drained::Failed(_) | Drained::SeenBefore { .. })
            | (
                MainEnd::Failed(_) | MainEnd::ReturnedBeforeTheStop,
                Drained::Clean | Drained::Failed(_) | Drained::SeenBefore { .. },
            ) => Exit::Failure,
        }
    }
}

impl<E: HasKind + 'static> Outcome<E> {
    /// Logs how the daemon ended, each failure with its kind, and gives its exit status. The end
    /// seen before the stop ([`Drained::SeenBefore`]'s `first`), which main's error may hold as
    /// itself or one of its sources, was logged with it then and is left out; every end of the
    /// drain is logged. An `#[error(transparent)]` wrapper hides its end from the sources, so
    /// that end is logged twice.
    fn logged(self) -> Exit {
        let exit = self.exit();
        match &self.main {
            MainEnd::Stopped => info!("stopped"),
            MainEnd::Failed(error) => {
                let cause = self.held_end().and_then(TaskEnd::cause);
                error!(
                    kind = %error.kind(),
                    cause = cause.map(tracing::field::display),
                    error = %ErrorChain(error),
                    "the main loop failed"
                );
            }
            MainEnd::ReturnedBeforeTheStop => {
                error!(
                    kind = %RunFailure::MainReturned,
                    "the main loop returned before the stop"
                );
            }
        }
        let task_failed = |end: &TaskEnd| {
            error!(
                kind = %end.kind(),
                cause = end.cause().map(tracing::field::display),
                error = %ErrorChain(end),
                "a task failed"
            );
        };
        match &self.drained {
            Drained::Clean => {}
            Drained::Failed(ends) => ends.iter().for_each(task_failed),
            Drained::SeenBefore { first, drained } => {
                if !self.main_holds(first) {
                    task_failed(first);
                }
                drained.iter().for_each(task_failed);
            }
        }
        exit
    }

    /// Whether main's error is `first`, the one end the supervisor handed out, or holds it as one
    /// of its sources: an end of `first`'s task and kind there can be no other.
    fn main_holds(&self, first: &TaskEnd) -> bool {
        self.held_end()
            .is_some_and(|held| (held.task(), held.kind()) == (first.task(), first.kind()))
    }

    /// The task's end main's error is, or holds as one of its sources; none for another error, or
    /// one behind an `#[error(transparent)]` wrapper.
    fn held_end(&self) -> Option<&TaskEnd> {
        let MainEnd::Failed(error) = &self.main else {
            return None;
        };
        let error: &(dyn Error + 'static) = error;
        iter::successors(Some(error), |&error| error.source())
            .find_map(|error| error.downcast_ref::<TaskEnd>())
    }
}

#[cfg(test)]
mod tests;
