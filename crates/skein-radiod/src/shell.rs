// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! radiod's loop (ADR-175 item 5): the one task that owns skein-radio-core's core, runs its
//! commands through the ports, and publishes one snapshot per step. Its lifecycle is typestate:
//! [`Started`] once the first plan is made, [`Ready`] once `READY=1` is sent, and only `Ready` runs
//! the loop, so no command runs before `READY=1` (#659, 2027-01-01).

use std::future::{self, Future};
use std::time;

use skein_api::radiod::{Assessment, BodyError, LastPlan, Revision, State};
use skein_common::error::{ErrorChain, HasKind as _};
use skein_common::radio::{Band, PerBand};
use skein_config::Loaded;
use skein_radio_core::{
    BandSteps, Command, Desired, Input, NoSuchAction, Observation, Outcome, RadioCore, Reading,
    Readings, Status, Step,
};
use skein_runtime::{Daemon, Notifier, NotifyError, Readied, TaskEnd};
use thiserror::Error;
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};
use tracing::field::display;
use tracing::{debug, error, info, warn};

use crate::action;
use crate::units::{Supplicants, UnitStates, unit_state};

/// The core, the ports its commands run through, and `/state`'s snapshot.
#[derive(Debug)]
struct Shell<U> {
    core: RadioCore,
    ports: Ports<U>,
    snapshot: watch::Sender<State>,
}

/// radiod once its core has made its first plan, before `READY=1`: the command that plan asks for
/// waits, as only [`Ready`] runs the loop.
#[derive(Debug)]
#[must_use = "radiod runs nothing until it is ready"]
pub(crate) struct Started<U> {
    shell: Shell<U>,
    pending: Option<Command>,
}

/// radiod once it has sent `READY=1`: its loop may run.
#[derive(Debug)]
#[must_use = "radiod runs nothing until its loop runs"]
pub(crate) struct Ready<U>(Started<U>);

/// What [`Started::ready`] led to.
#[derive(Debug)]
#[must_use = "only a ready radiod runs its loop"]
#[expect(
    clippy::large_enum_variant,
    reason = "one value at radiod's start, matched at once: a box would only add an allocation"
)]
pub(crate) enum Readiness<U> {
    /// `READY=1` was sent: the loop may run.
    Ready(Ready<U>),
    /// The stop was requested before `READY=1`, which was not sent: radiod runs no command, the
    /// first plan's included, and stops (ADR-183 item 1).
    Stopping,
}

impl<U: UnitStates> Started<U> {
    /// Starts the core on `loaded` and makes its first plan from the full observe it asks for
    /// (ADR-183 item 1). radiod does this before it sends `READY=1`, so `/state`'s `watch` is made
    /// from the first plan and always has one (#659, 2027-01-01).
    ///
    /// # Errors
    /// [`StartError`] if the core asks for no observe, if its first plan is none `/state` can
    /// carry, or if a task has ended before a read.
    pub(crate) async fn start<N: Notifier>(
        loaded: &Loaded,
        units: U,
        daemon: &mut Daemon<N>,
    ) -> Result<(Self, watch::Receiver<State>), StartError> {
        log_loaded(loaded);
        let ports = Ports::new(units);
        let (mut core, start) = RadioCore::start(Desired::from(loaded.assessment()), now());
        log_step(&start, &core.status(), Loudness::Info);
        let Some(Command::Observe(_)) = start.into_command() else {
            return Err(StartError::NoStartObserve);
        };
        let observation = ports.observe(daemon).await?;
        let (step, status) = stepped(&mut core, Input::Observed(observation));
        log_step(&step, &status, Loudness::Info);
        let plan = LastPlan::try_from((step.outcome(), &status)).map_err(StartError::FirstPlan)?;
        let (snapshot, receiver) = watch::channel(State {
            revision: loaded.revision().map(Revision::from),
            desired: Assessment::from(loaded.assessment()),
            plan,
        });
        let started = Self {
            shell: Shell {
                core,
                ports,
                snapshot,
            },
            pending: step.into_command(),
        };
        Ok((started, receiver))
    }

    /// Sends `READY=1`: only then may the loop run the first plan's command. Once the stop is
    /// requested, none is sent, and radiod is [`Readiness::Stopping`].
    ///
    /// # Errors
    /// [`NotifyError`] if the notice could not be sent: systemd would stop radiod at
    /// `TimeoutStartSec` anyway.
    pub(crate) fn ready<N: Notifier>(
        self,
        daemon: &Daemon<N>,
    ) -> Result<Readiness<U>, NotifyError> {
        Ok(match daemon.ready()? {
            Readied::Sent => Readiness::Ready(Ready(self)),
            Readied::Stopping => Readiness::Stopping,
        })
    }
}

impl<U: UnitStates> Ready<U> {
    /// Runs the loop until the daemon's stop (ADR-175 item 5). Each command's report goes to the
    /// core before any other input, and no command starts once the stop is requested, the first
    /// plan's included: the core plans again at radiod's next start (ADR-183 item 1). Between
    /// commands the loop waits for the stop, a supervised task's end, the watchdog's next ping
    /// (every half of `WatchdogSec`, ADR-192 item 1) or the core's deadline; each of them is
    /// cancel-safe, and a command is awaited, never raced, as its port bounds it (ADR-208).
    ///
    /// # Errors
    /// [`TaskEnd`] once a supervised task has ended: radiod then exits, and systemd restarts it.
    pub(crate) async fn run<N: Notifier>(self, daemon: &mut Daemon<N>) -> Result<(), TaskEnd> {
        /// What woke the loop.
        enum Woke {
            Stop,
            Ended(TaskEnd),
            Ping,
            Deadline,
        }

        let Self(Started {
            mut shell,
            mut pending,
        }) = self;
        let stop = daemon.stop();
        loop {
            while !stop.is_requested()
                && let Some(command) = pending.take()
            {
                pending = shell.execute(command, daemon).await?;
            }
            let ping = daemon.next_ping();
            let deadline = shell.core.next_deadline().map(Instant::from_std);
            let woke = tokio::select! {
                biased;
                () = stop.requested() => Woke::Stop,
                end = daemon.supervisor().ended() => Woke::Ended(end),
                () = at(ping) => Woke::Ping,
                () = at(deadline) => Woke::Deadline,
            };
            match woke {
                Woke::Stop => return Ok(()),
                Woke::Ended(end) => return Err(end),
                Woke::Ping => {
                    let _pinged = daemon.ping(Instant::now())?;
                }
                Woke::Deadline => pending = shell.step(Input::Deadline),
            }
        }
    }
}

impl<U: UnitStates> Shell<U> {
    /// Runs `command` through the ports and hands its report to the core: the next command.
    async fn execute<N: Notifier>(
        &mut self,
        command: Command,
        daemon: &mut Daemon<N>,
    ) -> Result<Option<Command>, TaskEnd> {
        Ok(match self.ports.execute(command, daemon).await? {
            Executed::Report(input) => self.step(input),
            // A fault of radiod's: the core waits for its next trigger, as an observe instead
            // would have it plan, run and fail again at once.
            Executed::Refused(error) => {
                error!(kind = error.kind(), error = %ErrorChain(&error), "a run's report its plan refuses");
                None
            }
        })
    }

    /// Hands `input` to the core at tokio's now, logs the step and publishes its snapshot, once:
    /// the last plan or verification, or the one before for an observe or a deadline not due.
    /// Gives the step's command.
    fn step(&mut self, input: Input) -> Option<Command> {
        let (step, status) = stepped(&mut self.core, input);
        let plan = match step.outcome() {
            Outcome::Observe(_) | Outcome::NotDue => None,
            Outcome::Planned(_)
            | Outcome::NothingToDo(_)
            | Outcome::Converged(_)
            | Outcome::Unconverged(_) => match LastPlan::try_from((step.outcome(), &status)) {
                Ok(plan) => Some(plan),
                // skein-api and the core disagree, a fault of radiod's: `/state` keeps the plan
                // before.
                Err(error) => {
                    error!(kind = error.kind(), error = %ErrorChain(&error), "a plan /state cannot carry");
                    None
                }
            },
        };
        let loudness = match step.outcome() {
            Outcome::NothingToDo(_)
                if plan
                    .as_ref()
                    .is_some_and(|plan| *plan == self.snapshot.borrow().plan) =>
            {
                Loudness::Debug
            }
            Outcome::Observe(_)
            | Outcome::NotDue
            | Outcome::Planned(_)
            | Outcome::NothingToDo(_)
            | Outcome::Converged(_)
            | Outcome::Unconverged(_) => Loudness::Info,
        };
        log_step(&step, &status, loudness);
        self.snapshot.send_modify(|state| {
            if let Some(plan) = plan {
                state.plan = plan;
            }
        });
        step.into_command()
    }
}

/// What the ports made of a command: the input that reports it, or a run report its own plan
/// refused, a fault of radiod's.
#[derive(Debug)]
enum Executed {
    Report(Input),
    Refused(NoSuchAction),
}

/// The ports the core's commands run through: each band's unit, until S3.02's nl80211.
#[derive(Debug)]
struct Ports<U> {
    units: U,
    supplicants: Supplicants,
}

impl<U: UnitStates> Ports<U> {
    /// The ports on `units`.
    fn new(units: U) -> Self {
        Self {
            units,
            supplicants: Supplicants::new(),
        }
    }

    /// Runs `command`: an observe's readings, or a run with the readings after it. An action that
    /// fails is logged here, once, with its error's chain.
    async fn execute<N: Notifier>(
        &self,
        command: Command,
        daemon: &mut Daemon<N>,
    ) -> Result<Executed, TaskEnd> {
        match command {
            Command::Observe(_) => Ok(Executed::Report(Input::Observed(
                self.observe(daemon).await?,
            ))),
            Command::Run(plan) => {
                let run = action::run(&plan);
                for (band, result) in run.iter() {
                    if let Err(error) = result {
                        warn!(%band, kind = %error.kind(), error = %ErrorChain(error), "an action failed");
                    }
                }
                let results = run.map(action::band_result);
                let readings = self.read(daemon).await?;
                Ok(
                    match plan.ran(results[Band::Mesh24], results[Band::Mesh5], readings) {
                        Ok(ran) => Executed::Report(Input::Ran(ran)),
                        Err(error) => Executed::Refused(error),
                    },
                )
            }
        }
    }

    /// An observe: what the shell reads of each band, with no band adopted (ADR-191's reads come
    /// with S3.02 and S3.04) and no TX level bound handed: `Observation::new`'s are `Unread`, which
    /// the core reads only on an adoption (ADR-226 item 7); the shell's part is #969.
    async fn observe<N: Notifier>(&self, daemon: &mut Daemon<N>) -> Result<Observation, TaskEnd> {
        Ok(Observation::new(self.read(daemon).await?))
    }

    /// What the shell reads of each band: its unit's state, until S3.02 and S3.05 read the rest.
    async fn read<N: Notifier>(
        &self,
        daemon: &mut Daemon<N>,
    ) -> Result<PerBand<Readings>, TaskEnd> {
        let mesh24 = self.read_band(Band::Mesh24, daemon).await?;
        let mesh5 = self.read_band(Band::Mesh5, daemon).await?;
        Ok(PerBand::new(mesh24, mesh5))
    }

    /// `band`'s readings: its unit's state (ADR-196 item 4). A read that fails is unread, logged
    /// with its kind: the core then takes the unit as one that may run.
    async fn read_band<N: Notifier>(
        &self,
        band: Band,
        daemon: &mut Daemon<N>,
    ) -> Result<Readings, TaskEnd> {
        let unit = self.supplicants.unit(band);
        let unit = match call(daemon, || self.units.state(unit)).await? {
            Ok(state) => Reading::Known(unit_state(state)),
            Err(error) => {
                warn!(%band, kind = error.kind(), error = %ErrorChain(&error), "a unit's state unread");
                Reading::Unknown
            }
        };
        Ok(Readings {
            unit,
            ..Readings::UNKNOWN
        })
    }
}

/// Pings the watchdog, then makes and awaits the port call `call` (ADR-192 item 1): every port call
/// goes through here, so none starts without its ping.
async fn call<N: Notifier, F: Future>(
    daemon: &mut Daemon<N>,
    call: impl FnOnce() -> F,
) -> Result<F::Output, TaskEnd> {
    let _pinged = daemon.ping(Instant::now())?;
    Ok(call().await)
}

/// One step of `core` on `input` at tokio's now, and its status after it.
fn stepped(core: &mut RadioCore, input: Input) -> (Step, Status) {
    let step = core.handle(input, now());
    let status = core.status();
    (step, status)
}

/// tokio's now, as the core takes it: the shell's one clock (ADR-175 item 5).
fn now() -> time::Instant {
    Instant::now().into_std()
}

/// Completes at `instant`; never without one.
async fn at(instant: Option<Instant>) {
    match instant {
        Some(instant) => sleep_until(instant).await,
        None => future::pending().await,
    }
}

/// Logs the configuration radiod loaded, with the error that keeps both bands down if it has one.
fn log_loaded(loaded: &Loaded) {
    let revision = loaded.revision().map(display);
    match loaded.assessment().config() {
        Ok(_) => info!(revision, "configuration loaded"),
        Err(error) => warn!(
            kind = %error.kind(),
            error = %ErrorChain(error),
            revision,
            "the configuration keeps both bands down"
        ),
    }
}

/// How a plan is logged: at info, or at debug where it has nothing to do and is the same as the
/// last plan, as a settled node's is at every periodic observe (#840's review, 2027-01-01).
#[derive(Debug, Clone, Copy)]
enum Loudness {
    Info,
    Debug,
}

/// An event at `loudness`'s level: tracing's macros take their level as a constant.
macro_rules! plan_event {
    ($loudness:expr, $($event:tt)+) => {
        match $loudness {
            Loudness::Info => info!($($event)+),
            Loudness::Debug => debug!($($event)+),
        }
    };
}

/// Logs `step`, and every plan with its reasons at `loudness` (#659, 2027-01-01): `/state` keeps
/// only the last plan, and the log what came before it, such as the stop before a start that never
/// came.
fn log_step(step: &Step, status: &Status, loudness: Loudness) {
    let outcome = step.outcome().kind();
    match step.outcome() {
        Outcome::Observe(wake) => debug!(%outcome, wake = %wake.kind(), "step"),
        Outcome::NotDue => debug!(%outcome, "step"),
        Outcome::Planned(_)
        | Outcome::NothingToDo(_)
        | Outcome::Converged(_)
        | Outcome::Unconverged(_) => {
            for (band, band_status) in status.bands.iter() {
                match &band_status.steps {
                    Some(BandSteps::Settled(settled)) => {
                        plan_event!(loudness, %outcome, %band, settled = %settled, "plan");
                    }
                    Some(BandSteps::Act(actions)) => {
                        for action in actions {
                            plan_event!(loudness, %outcome, %band, %action, "plan");
                        }
                    }
                    None => {}
                }
            }
        }
    }
}

/// Why the core could not make its first plan; radiod's [`Failure`](crate::Failure) takes its leaf
/// cause.
#[derive(Debug, Error)]
pub(crate) enum StartError {
    /// The core asked for no observe at its start, against its contract (ADR-183 item 1; #845).
    #[error("the core asked for no observe at its start")]
    NoStartObserve,
    /// The first plan is none `/state` can carry: skein-api and the core disagree.
    #[error("a first plan /state cannot carry")]
    FirstPlan(#[source] BodyError),
    /// A supervised task ended before a read, so no ping could precede it.
    #[error("a supervised task ended")]
    Task(#[from] TaskEnd),
}

#[cfg(test)]
mod tests;
