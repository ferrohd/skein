// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! radiod's core as ADR-175 item 3 shapes it: inputs in, effects out as data. The shell observes
//! when the core asks, runs the plans it gives, and hands back what happened.

use std::time::Instant;

use skein_common::config::{self, BandRules, BandVerdict, Mesh5Plan, Mesh24Plan};
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use skein_common::regulatory::{Band, PerBand};
use skein_common::tx_power::TxPower;
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};

use crate::desired::Desired;
use crate::observed::{Applied, Observed, ObservedBand, Readings};
use crate::plan::{self, BandAction, BandActionKind, BandSteps, Extent, Plan, Settled};
use crate::wake::{EventSource, Loss, PERIODIC_OBSERVE, Scope, Wake};

/// What the shell hands the core.
#[derive(Debug)]
pub enum Input {
    /// The configuration was read again, after `/apply` (ADR-182): the new desired state (ADR-183
    /// item 2). Boxed, as it holds both bands' plans.
    Desired(Box<Desired>),
    /// A kernel or `wpa_supplicant` event, a burst coalesced into one (ADR-183 item 2).
    Event(EventSource),
    /// Events were lost (ADR-183 item 3).
    Lost(Loss),
    /// [`RadioCore::next_deadline`] came.
    Deadline,
    /// What the shell has read of each band after a [`Command::Observe`]: its readings of every
    /// band, which replace those before, the parts it did not read again as it last read them.
    Observed(PerBand<Readings>),
    /// How a [`Command::Run`] went, and what the shell read after it.
    Ran(Ran),
}

/// What the core asks the shell to do.
#[derive(Debug)]
pub enum Command {
    /// Observe, for this reason, as much as [`Wake::scope`] says, and hand back
    /// [`Input::Observed`].
    Observe(Wake),
    /// Run each band's actions in order, stopping a band's at its first failure, observe again,
    /// and hand back [`Input::Ran`] (ADR-175 item 4).
    Run(Plan),
}

/// What the core decided, and why (AGENTS.md *Decisions return outcomes with reasons*).
#[derive(Debug, Clone, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(OutcomeKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of an [`Outcome`]. The text form is its label."
)]
pub enum Outcome {
    /// It asks for an observe, for this reason (ADR-183).
    #[strum_discriminants(strum(to_string = "observe"))]
    Observe(Wake),
    /// The deadline came before the periodic observe is due: nothing to do yet.
    #[strum_discriminants(strum(to_string = "not-due"))]
    NotDue,
    /// The readings leave these bands something to do; it asks the shell to run the plan.
    #[strum_discriminants(strum(to_string = "planned"))]
    Planned(NonEmpty<Band>),
    /// The readings leave every band nothing to do, each for its reason.
    #[strum_discriminants(strum(to_string = "nothing-to-do"))]
    NothingToDo(PerBand<Settled>),
    /// After a run, every band is as desired, each for its reason.
    #[strum_discriminants(strum(to_string = "converged"))]
    Converged(PerBand<Settled>),
    /// After a run, these bands still have something to do: an action failed, or a reading
    /// differs. Verifying runs nothing: the next wake-up plans them again, at the latest the
    /// periodic observe, with no backoff (ADR-189).
    #[strum_discriminants(strum(to_string = "unconverged"))]
    Unconverged(NonEmpty<Band>),
}

impl TextForm for OutcomeKind {
    const WHAT: &'static str = "outcome";
}

impl Outcome {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(&self) -> OutcomeKind {
        self.into()
    }
}

/// What one input made the core do (ADR-175 item 3): its outcome, and the commands for the shell.
#[must_use = "the shell runs the step's commands"]
#[derive(Debug)]
pub struct Step {
    /// What the core decided, and why.
    pub outcome: Outcome,
    /// What the shell runs, in order.
    pub commands: Vec<Command>,
}

impl Step {
    /// An outcome with no command.
    const fn only(outcome: Outcome) -> Self {
        Self {
            outcome,
            commands: Vec::new(),
        }
    }
}

/// How the shell's run of one band's actions went. `P` is the band's plan.
#[derive(Debug)]
pub struct BandRan<P> {
    /// The actions that ran, in the plan's order.
    pub done: Vec<BandAction<P>>,
    /// The action that failed after them, if one did; none of the band's later actions ran.
    pub failure: Option<Failure>,
}

/// An action that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    /// The action's kind.
    pub action: BandActionKind,
    /// Its error's `kind()`, a stable, low-cardinality label.
    pub error: &'static str,
}

/// How a [`Command::Run`] went (ADR-175 item 4): each band's actions, and what the shell read
/// after them.
#[derive(Debug)]
pub struct Ran {
    /// How `mesh24`'s actions went.
    pub mesh24: BandRan<Mesh24Plan>,
    /// How `mesh5`'s actions went.
    pub mesh5: BandRan<Mesh5Plan>,
    /// What the shell read of each band after the run.
    pub readings: PerBand<Readings>,
}

/// What `/status` shows of a band: plain data, never a secret.
#[derive(Debug, Clone)]
pub struct BandStatus {
    /// What the configuration asks: run, or down with its reason (05 §5.4).
    pub verdict: BandVerdict<()>,
    /// The formula's TX power while the band should run, where it is known: the level, the term
    /// that limits it and the estimated EIRP (05 §5.2 step 7).
    pub tx_power: Option<TxPower>,
    /// What radiod applied.
    pub applied: Applied<()>,
    /// What the shell read last.
    pub readings: Readings,
    /// What the last plan or verification left to do; `None` before the first.
    pub steps: Option<BandSteps<()>>,
    /// The action that failed in the last run, if one did.
    pub failure: Option<Failure>,
}

/// What `/status` shows (ADR-175 item 3): plain data, never a secret.
#[derive(Debug, Clone)]
pub struct Status {
    /// Each band's.
    pub bands: PerBand<BandStatus>,
}

/// radiod's core (ADR-175): a level-triggered reconciler. It holds the desired state, what it
/// observed and its record of what it applied; it asks the shell to observe on every wake-up of
/// ADR-183, plans from the whole state when the readings come, and verifies after a run. What a
/// run leaves undone, such as a band whose action failed, is planned again at the next wake-up,
/// at the latest the periodic observe [`PERIODIC_OBSERVE`] after the last full one, with no
/// backoff and no state kept for it (ADR-189).
///
/// The shell runs a step's commands in order and hands each one's result to the core before any
/// other input (ADR-175 item 5: the task that owns the core runs them).
///
/// # Examples
/// ```
/// use skein_common::regulatory::PerBand;
/// use skein_radio_core::testing::{self, GROUND};
/// use skein_radio_core::{Command, Input, OutcomeKind, PERIODIC_OBSERVE, RadioCore, Readings};
///
/// let t0 = testing::start();
/// let (mut core, step) = RadioCore::start(testing::desired(GROUND), t0);
/// assert_eq!(step.outcome.kind(), OutcomeKind::Observe);
/// assert_eq!(core.next_deadline(), t0.checked_add(PERIODIC_OBSERVE));
///
/// let readings = PerBand::new(Readings::UNKNOWN, Readings::UNKNOWN);
/// let step = core.handle(Input::Observed(readings), t0);
/// assert!(matches!(step.commands.as_slice(), [Command::Run(_)]));
/// ```
#[derive(Debug)]
pub struct RadioCore {
    desired: Desired,
    observed: Observed,
    next_full_observe: Option<Instant>,
    steps: PerBand<Option<BandSteps<()>>>,
    failures: PerBand<Option<Failure>>,
}

impl RadioCore {
    /// The core at `now`, with the desired state of the configuration radiod read at start. The
    /// shell has subscribed to its event sources first, so the core asks for a full observe
    /// (ADR-183 item 1).
    #[must_use = "the first step asks the shell to observe"]
    pub fn start(desired: Desired, now: Instant) -> (Self, Step) {
        let mut core = Self {
            desired,
            observed: Observed::at_start(),
            next_full_observe: None,
            steps: PerBand::new(None, None),
            failures: PerBand::new(None, None),
        };
        let step = core.observe(Wake::Start, now);
        (core, step)
    }

    /// Handles one input at `now`.
    pub fn handle(&mut self, input: Input, now: Instant) -> Step {
        match input {
            Input::Desired(desired) => {
                self.desired = *desired;
                self.observe(Wake::DesiredChanged, now)
            }
            Input::Event(source) => self.observe(Wake::Event(source), now),
            Input::Lost(loss) => self.observe(Wake::Lost(loss), now),
            Input::Deadline => match self.next_full_observe {
                Some(due) if now >= due => self.observe(Wake::Periodic, now),
                Some(_) | None => Step::only(Outcome::NotDue),
            },
            Input::Observed(readings) => {
                self.observed.read(readings);
                self.plan(now)
            }
            Input::Ran(ran) => {
                self.record(ran);
                self.verify(now)
            }
        }
    }

    /// When the core wants [`Input::Deadline`]: the periodic full observe ([`PERIODIC_OBSERVE`]
    /// after the last). `None` only if that instant cannot be represented.
    #[must_use]
    pub const fn next_deadline(&self) -> Option<Instant> {
        self.next_full_observe
    }

    /// What `/status` shows: plain data, never a secret.
    #[must_use]
    pub fn status(&self) -> Status {
        let mesh24 = band_status(
            self.desired.mesh24(),
            self.observed.mesh24(),
            self.steps[Band::Mesh24].clone(),
            self.failures[Band::Mesh24],
        );
        let mesh5 = band_status(
            self.desired.mesh5(),
            self.observed.mesh5(),
            self.steps[Band::Mesh5].clone(),
            self.failures[Band::Mesh5],
        );
        Status {
            bands: PerBand::new(mesh24, mesh5),
        }
    }

    /// Asks for an observe for `wake`; a full one moves the periodic deadline (ADR-183 item 4).
    fn observe(&mut self, wake: Wake, now: Instant) -> Step {
        match wake.scope() {
            Scope::Full => self.next_full_observe = now.checked_add(PERIODIC_OBSERVE),
            Scope::Again => {}
        }
        Step {
            outcome: Outcome::Observe(wake),
            commands: vec![Command::Observe(wake)],
        }
    }

    /// Plans from the whole state, and asks the shell to run the plan if it does something.
    fn plan(&mut self, now: Instant) -> Step {
        let plan = plan::plan(&self.desired, &self.observed, now);
        match self.keep(&plan) {
            Extent::Acting(bands) => Step {
                outcome: Outcome::Planned(bands),
                commands: vec![Command::Run(plan)],
            },
            Extent::Settled(settled) => Step::only(Outcome::NothingToDo(settled)),
        }
    }

    /// Records what ran, and the readings after it.
    fn record(&mut self, ran: Ran) {
        let Ran {
            mesh24,
            mesh5,
            readings,
        } = ran;
        self.failures = PerBand::new(mesh24.failure, mesh5.failure);
        self.observed.record(mesh24.done, mesh5.done);
        self.observed.read(readings);
    }

    /// Plans from the state after a run to verify it, and runs nothing (ADR-175 item 4): a band
    /// left with something to do waits for the next wake-up (ADR-189).
    fn verify(&mut self, now: Instant) -> Step {
        let plan = plan::plan(&self.desired, &self.observed, now);
        match self.keep(&plan) {
            Extent::Acting(bands) => Step::only(Outcome::Unconverged(bands)),
            Extent::Settled(settled) => Step::only(Outcome::Converged(settled)),
        }
    }

    /// Keeps what `plan` leaves each band to do, for the status, and gives its extent.
    fn keep(&mut self, plan: &Plan) -> Extent {
        self.steps = plan.without_plans().map(Some);
        plan.extent()
    }
}

/// What `/status` shows of a band: its verdict, what the core knows of it, and the steps and
/// failure the core kept.
fn band_status<R: BandRules>(
    verdict: &BandVerdict<config::Plan<R>>,
    observed: &ObservedBand<config::Plan<R>>,
    steps: Option<BandSteps<()>>,
    failure: Option<Failure>,
) -> BandStatus {
    let readings = *observed.readings();
    let tx_power = match verdict {
        BandVerdict::Run(plan) => plan::desired_tx_power(plan.tx_ceiling(), readings),
        BandVerdict::Down(_) => None,
    };
    BandStatus {
        verdict: verdict.as_ref().map(|_| ()),
        tx_power,
        applied: observed.applied().as_ref().map(|_| ()),
        readings,
        steps,
        failure,
    }
}

#[cfg(test)]
mod tests;
