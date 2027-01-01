// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The shell's report of a run (ADR-175 item 4), built only from the plan it ran: the shell says
//! of each band whether its actions all ran or which one failed, and
//! [`Plan::ran`](crate::Plan::ran) makes the report from the plan's own actions. So the core
//! records only actions the planner made, of the band they were made for, and never one that
//! failed.

use skein_common::radio::{Band, PerBand};
use skein_config::{Mesh5Plan, Mesh24Plan};
use thiserror::Error;

use crate::observed::{Observed, Readings};
use crate::plan::{BandAction, BandActionKind, BandSteps};

/// How the shell's run of one band's actions went: it runs them in order and stops at the first
/// that fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BandResult {
    /// Every action ran, none if the band had nothing to do.
    Done,
    /// The action of this kind failed: the ones before it ran, and none after it.
    Failed {
        /// The kind of the action that failed; a band's steps have one action of each kind at
        /// most.
        at: BandActionKind,
        /// Its error's `kind()`, a stable, low-cardinality label.
        error: &'static str,
    },
}

/// A band's report names a failed action its steps do not have: a fault of the shell's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{band} has no {action} action that could have failed")]
pub struct NoSuchAction {
    band: Band,
    action: BandActionKind,
}

impl NoSuchAction {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        "no-such-action"
    }

    /// The band whose report named it.
    #[must_use]
    pub const fn band(&self) -> Band {
        self.band
    }

    /// The kind of action the report named.
    #[must_use]
    pub const fn action(&self) -> BandActionKind {
        self.action
    }
}

/// An action that failed, as the status shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    /// The action's kind.
    pub action: BandActionKind,
    /// Its error's `kind()`, a stable, low-cardinality label.
    pub error: &'static str,
}

/// An action of the plan that failed, without its plan, which no record takes from a failed
/// action, and its error's `kind()`.
#[derive(Debug)]
struct Failed {
    action: BandAction<()>,
    error: &'static str,
}

/// How a run of one band's actions went: the actions that ran, in the plan's order, and the one
/// that failed after them, if one did.
#[derive(Debug)]
struct BandRan<P> {
    done: Vec<BandAction<P>>,
    failed: Option<Failed>,
}

impl<P> BandRan<P> {
    /// What `result` says of `band`'s `steps`.
    fn of(band: Band, steps: BandSteps<P>, result: BandResult) -> Result<Self, NoSuchAction> {
        let mut done = steps.into_actions();
        match result {
            BandResult::Done => Ok(Self { done, failed: None }),
            BandResult::Failed { at, error } => {
                let failed = done
                    .iter()
                    .position(|action| action.kind() == at)
                    .ok_or(NoSuchAction { band, action: at })?;
                let action = done.remove(failed).without_plan();
                done.truncate(failed);
                Ok(Self {
                    done,
                    failed: Some(Failed { action, error }),
                })
            }
        }
    }

    /// The actions that ran, the one that failed, and how it failed.
    fn into_parts(self) -> (Vec<BandAction<P>>, Option<BandAction<()>>, Option<Failure>) {
        match self.failed {
            Some(Failed { action, error }) => {
                let failure = Failure {
                    action: action.kind(),
                    error,
                };
                (self.done, Some(action), Some(failure))
            }
            None => (self.done, None, None),
        }
    }
}

/// How a [`Command::Run`](crate::Command::Run) went (ADR-175 item 4): each band's actions that
/// ran and the one that failed, and what the shell read after them. Only
/// [`Plan::ran`](crate::Plan::ran) makes one, from the plan that ran. Its fields are private, so
/// the shell cannot write a report, not even one that changes a real report's readings:
///
/// ```compile_fail,E0451
/// use skein_common::radio::PerBand;
/// use skein_radio_core::{Ran, Readings};
///
/// fn forge(ran: Ran) -> Ran {
///     Ran { readings: PerBand::new(Readings::UNKNOWN, Readings::UNKNOWN), ..ran }
/// }
/// ```
#[derive(Debug)]
pub struct Ran {
    mesh24: BandRan<Mesh24Plan>,
    mesh5: BandRan<Mesh5Plan>,
    readings: PerBand<Readings>,
}

impl Ran {
    /// The report of a plan's run, from its steps and what the shell says of them.
    pub(crate) fn of(
        mesh24: BandSteps<Mesh24Plan>,
        mesh24_result: BandResult,
        mesh5: BandSteps<Mesh5Plan>,
        mesh5_result: BandResult,
        readings: PerBand<Readings>,
    ) -> Result<Self, NoSuchAction> {
        Ok(Self {
            mesh24: BandRan::of(Band::Mesh24, mesh24, mesh24_result)?,
            mesh5: BandRan::of(Band::Mesh5, mesh5, mesh5_result)?,
            readings,
        })
    }

    /// Records the actions that ran, each band's failed one (ADR-227), and the readings after them
    /// in `observed`, and gives each band's failed action, if one failed.
    pub(crate) fn record(self, observed: &mut Observed) -> PerBand<Option<Failure>> {
        let Self {
            mesh24,
            mesh5,
            readings,
        } = self;
        let (mesh24_done, mesh24_failed, mesh24_failure) = mesh24.into_parts();
        let (mesh5_done, mesh5_failed, mesh5_failure) = mesh5.into_parts();
        observed.record(
            mesh24_done,
            mesh24_failed.as_ref(),
            mesh5_done,
            mesh5_failed.as_ref(),
        );
        observed.read(readings);
        PerBand::new(mesh24_failure, mesh5_failure)
    }
}
