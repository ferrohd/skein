// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! [`run`]: a daemon's process, from its logging to its exit status, around its main loop; and
//! [`Daemon`], what the main loop holds of it (ADR-175 item 5, ADR-192 item 1, ADR-206).

use std::error::Error;
use std::future::Future;
use std::io;
use std::pin::pin;
use std::process::ExitCode;

use skein_common::error::ErrorChain;
use thiserror::Error;
use tokio::runtime::Builder;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::Instant;
use tracing::{error, info, warn};

use crate::log::{self, Logging};
use crate::notify::{Notice, Notifier, NotifyError, SdNotify};
use crate::watchdog::{Pinged, Watchdog, WatchdogTimeout};
use crate::{Drained, Stop, Supervisor, TaskEnd};

/// An error with a stable, low-cardinality label for logs, status and metrics: a daemon's own, for
/// its exit's log.
pub trait HasKind {
    /// The label.
    fn kind(&self) -> &'static str;
}

impl HasKind for TaskEnd {
    fn kind(&self) -> &'static str {
        Self::kind(self)
    }
}

impl HasKind for NotifyError {
    fn kind(&self) -> &'static str {
        Self::kind(self)
    }
}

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
    /// due and before each command it runs (ADR-192 item 1).
    ///
    /// # Errors
    /// [`Unhealthy::Task`] once a task has ended, as no ping is sent then; [`Unhealthy::Notify`]
    /// if the ping could not be sent.
    pub fn ping(&mut self, now: Instant) -> Result<Pinged, Unhealthy> {
        let healthy = self.supervisor.healthy()?;
        Ok(self.watchdog.ping(healthy, now)?)
    }

    /// Tells the service manager the daemon has started (`READY=1`): once its configuration is
    /// loaded and its socket bound. Nothing once the stop is requested, as the daemon is stopping.
    ///
    /// # Errors
    /// [`NotifyError`] if the notice could not be sent.
    pub fn ready(&self) -> Result<(), NotifyError> {
        if self.supervisor.stop().is_requested() {
            return Ok(());
        }
        self.watchdog.notifier().notify(Notice::Ready)
    }
}

/// Why the watchdog was not pinged.
#[derive(Debug, Error)]
pub enum Unhealthy {
    /// A task ended, failed or panicked.
    #[error(transparent)]
    Task(#[from] TaskEnd),
    /// The ping could not be sent.
    #[error(transparent)]
    Notify(#[from] NotifyError),
}

impl Unhealthy {
    /// Stable, low-cardinality label for logs, status and metrics: its cause's.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Task(end) => end.kind(),
            Self::Notify(error) => error.kind(),
        }
    }
}

impl HasKind for Unhealthy {
    fn kind(&self) -> &'static str {
        Self::kind(self)
    }
}

/// Runs a daemon's process around its main loop `main` (ADR-206):
/// - its logs go to the journal (stderr without it), and a panic is logged at error level;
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
    E: Error + HasKind + 'static,
{
    match log::init() {
        Logging::Journald | Logging::Kept => {}
        Logging::Stderr { journald } => {
            warn!(error = %journald, "no journal: logging to stderr");
        }
    }
    std::panic::set_hook(Box::new(|panic| error!(kind = "panic", "{panic}")));
    let runtime = match Builder::new_current_thread().enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => {
            error!(kind = "runtime", error = %error, "no runtime");
            return ExitCode::FAILURE;
        }
    };
    let outcome = runtime.block_on(async {
        let signal = stop_signal()?;
        let timeout = WatchdogTimeout::from_env();
        Ok::<_, io::Error>(supervise(SdNotify::new(), timeout, signal, main).await)
    });
    // In sync code, once `block_on` has returned (ADR-157 item 4).
    drop(runtime);
    match outcome {
        Ok(outcome) => outcome.logged().into(),
        Err(error) => {
            error!(kind = "signal", error = %error, "the stop signals could not be listened to");
            ExitCode::FAILURE
        }
    }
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
        warn!(kind = error.kind(), error = %ErrorChain(&error), "no STOPPING=1");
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
            (MainEnd::Stopped, Drained::Failed(_))
            | (
                MainEnd::Failed(_) | MainEnd::ReturnedBeforeTheStop,
                Drained::Clean | Drained::Failed(_),
            ) => Exit::Failure,
        }
    }
}

impl<E: Error + HasKind + 'static> Outcome<E> {
    /// Logs how the daemon ended, each failure with its kind, and gives its exit status.
    fn logged(self) -> Exit {
        let exit = self.exit();
        match &self.main {
            MainEnd::Stopped => info!("stopped"),
            MainEnd::Failed(error) => {
                error!(kind = error.kind(), error = %ErrorChain(error), "the main loop failed");
            }
            MainEnd::ReturnedBeforeTheStop => {
                error!(
                    kind = "main-returned",
                    "the main loop returned before the stop"
                );
            }
        }
        if let Drained::Failed(ends) = &self.drained {
            for end in ends {
                error!(kind = end.kind(), error = %ErrorChain(end), "a task failed in the drain");
            }
        }
        exit
    }
}

#[cfg(test)]
mod tests;
