// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A plan's run while no port runs its actions (ADR-189; #659, 2027-01-01): nl80211's join with
//! S3.02, the units' jobs with S3.04. Each band with actions fails at its first, with the
//! [`ActionError`] that says why.

use skein_common::error::HasKind;
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::PerBand;
use skein_radio_core::{BandActionKind, BandResult, BandSteps, Plan};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// Why an action failed in a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(ActionErrorKind),
    derive(Hash, Display, EnumString, IntoStaticStr, VariantArray),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of an [`ActionError`]. The text form is its label, the run report's error."
)]
pub(crate) enum ActionError {
    /// No port runs this kind of action yet.
    #[error("no port runs {0} yet")]
    #[strum_discriminants(strum(to_string = "no-port"))]
    NoPort(BandActionKind),
}

impl TextForm for ActionErrorKind {
    const WHAT: &'static str = "action error";
}

impl HasKind for ActionError {
    type Kind = ActionErrorKind;

    /// Its strum discriminant (ADR-216).
    fn kind(&self) -> ActionErrorKind {
        self.into()
    }
}

impl ActionError {
    /// The action that failed.
    pub(crate) const fn action(self) -> BandActionKind {
        match self {
            Self::NoPort(action) => action,
        }
    }
}

impl From<ActionError> for BandResult {
    /// The core's report of the band whose action failed with `error` (ADR-189): the action and
    /// the error's label.
    fn from(error: ActionError) -> Self {
        Self::Failed {
            at: error.action(),
            error: error.kind().into(),
        }
    }
}

/// How each band of `plan` runs while no port runs an action: a settled band is done, and a band
/// with actions fails at its first with [`ActionError::NoPort`], which [`Plan::ran`] takes as the
/// band's own. No action is reported done that did not run.
pub(crate) fn run(plan: &Plan) -> PerBand<Result<(), ActionError>> {
    PerBand::new(run_band(plan.mesh24()), run_band(plan.mesh5()))
}

/// A band's run as the core's report has it (ADR-189): done, or failed at its action with its
/// error's label (#901 types the label).
pub(crate) fn band_result(run: Result<(), ActionError>) -> BandResult {
    match run {
        Ok(()) => BandResult::Done,
        Err(error) => BandResult::from(error),
    }
}

/// One band's run: done when settled, else failed at its first action.
fn run_band<P>(steps: &BandSteps<P>) -> Result<(), ActionError> {
    match steps {
        BandSteps::Settled(_) => Ok(()),
        BandSteps::Act(actions) => Err(ActionError::NoPort(actions.first().kind())),
    }
}

#[cfg(test)]
mod tests;
