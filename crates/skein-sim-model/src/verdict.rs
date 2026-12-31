// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's asserts judged by what it measured (ADR-127): each assert's samples, from its metric
//! in its window (`samples`), then each of its thresholds on their aggregation ([`Samples`]). A
//! threshold without samples is `no-data`, which fails as a broken one does: a run that measured
//! nothing proves nothing.

use std::fmt;
use std::time::Duration;

use skein_common::non_empty::NonEmpty;
use thiserror::Error;

use crate::records::{Measurements, PlayedEvent};
use crate::scenario::{Assert, EventKind, FlowName, FlowWindow, Metric, Run, Threshold};

mod radio;
mod routes;
mod samples;
mod statistics;
#[cfg(test)]
mod test_support;

pub use statistics::Samples;

/// A window of the run: `[start, end)`, from its t = 0; empty if it ends at its start or before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub(crate) start: Duration,
    pub(crate) end: Duration,
}

impl Window {
    /// When it starts.
    #[must_use]
    pub const fn start(self) -> Duration {
        self.start
    }

    /// When it ends.
    #[must_use]
    pub const fn end(self) -> Duration {
        self.end
    }

    pub(crate) fn contains(self, t: Duration) -> bool {
        self.start <= t && t < self.end
    }
}

/// An assert, judged.
#[derive(Debug, Clone, PartialEq)]
pub struct Judgement<'r> {
    /// The assert.
    pub assert: &'r Assert,
    /// Its window in the run, which ends when the measurements do.
    pub window: Window,
    /// Its metric's samples in its window.
    pub(crate) samples: Samples,
    /// Each threshold, in the assert's order, with its verdict.
    pub verdicts: NonEmpty<(Threshold, Verdict)>,
}

impl Judgement<'_> {
    /// How many samples its metric had in its window.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.samples.count()
    }

    /// Whether every threshold held.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.verdicts
            .iter()
            .all(|(_, verdict)| matches!(verdict, Verdict::Pass { .. }))
    }
}

/// A threshold's verdict, with the aggregation it judged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    /// It held.
    Pass {
        /// The aggregation of the samples.
        value: f64,
    },
    /// It did not.
    Fail {
        /// The aggregation of the samples.
        value: f64,
    },
    /// There were no samples to judge.
    NoData,
}

impl Verdict {
    /// The verdict of `threshold` on `samples`.
    #[must_use]
    pub(crate) fn of(threshold: Threshold, samples: &Samples) -> Self {
        match samples.aggregate(threshold.aggregation()) {
            None => Self::NoData,
            Some(value) if threshold.holds(value) => Self::Pass { value },
            Some(value) => Self::Fail { value },
        }
    }

    /// Stable, low-cardinality label: `pass`, `fail` or `no-data`, the report's `verdict`.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::Pass { .. } => "pass",
            Self::Fail { .. } => "fail",
            Self::NoData => "no-data",
        }
    }

    /// The aggregation it judged, if there were samples.
    #[must_use]
    pub const fn value(self) -> Option<f64> {
        match self {
            Self::Pass { value } | Self::Fail { value } => Some(value),
            Self::NoData => None,
        }
    }

    /// Why, for `threshold`: the aggregation against its bound.
    #[must_use]
    pub const fn reason(self, threshold: Threshold) -> Reason {
        Reason {
            verdict: self,
            threshold,
        }
    }
}

/// Why a threshold got its verdict, as the report writes it: `p(95) = 2.1, not < 1.5`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reason {
    verdict: Verdict,
    threshold: Threshold,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (aggregation, comparison, bound) = (
            self.threshold.aggregation(),
            self.threshold.comparison(),
            self.threshold.bound(),
        );
        match self.verdict {
            Verdict::Pass { value } => write!(f, "{aggregation} = {value}, {comparison} {bound}"),
            Verdict::Fail { value } => {
                write!(f, "{aggregation} = {value}, not {comparison} {bound}")
            }
            Verdict::NoData => f.write_str("no samples in the window"),
        }
    }
}

/// Asserts that can judge a run: its own ([`Fitting::own`]), or those of another scenario's run
/// with its nodes and flows ([`fits`]). Only those two make one, so [`judge`] judges no other.
///
/// ```compile_fail,E0451
/// use skein_sim_model::scenario::{Assert, Run};
/// use skein_sim_model::verdict::Fitting;
///
/// fn forged<'r>(run: &'r Run, asserts: &'r [Assert]) -> Fitting<'r, 'r> {
///     Fitting { run, asserts }
/// }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Fitting<'r, 'a> {
    run: &'r Run,
    asserts: &'a [Assert],
}

impl<'r> Fitting<'r, 'r> {
    /// `run`'s own asserts.
    #[must_use]
    pub fn own(run: &'r Run) -> Self {
        Self {
            run,
            asserts: run.asserts(),
        }
    }
}

impl<'r, 'a> Fitting<'r, 'a> {
    /// The run they judge.
    #[must_use]
    pub const fn run(self) -> &'r Run {
        self.run
    }

    /// The asserts, in their scenario's order.
    #[must_use]
    pub const fn asserts(self) -> &'a [Assert] {
        self.asserts
    }
}

/// Judges the asserts of `fitting` by what its run measured, `measured`, in the asserts' order.
///
/// # Errors
/// [`VerdictError`] if `measured` lacks the records of a flow an assert measures, or holds
/// another kind of records for it.
pub fn judge<'a>(
    fitting: Fitting<'_, 'a>,
    measured: &Measurements,
) -> Result<Vec<Judgement<'a>>, VerdictError> {
    let run = fitting.run;
    fitting
        .asserts
        .iter()
        .map(|assert| {
            let (window, samples) = sampled(assert.metric(), assert.window(), run, measured)?;
            let verdicts = assert
                .thresholds()
                .clone()
                .mapped(|threshold| (threshold, Verdict::of(threshold, &samples)));
            Ok(Judgement {
                assert,
                window,
                samples,
                verdicts,
            })
        })
        .collect()
}

/// The samples of `metric` in the window `of` of `run`, by what it measured, `measured`, with that
/// window as the measurements end it: an assert's (ADR-127), or a comparison's in one of its runs
/// (ADR-173).
///
/// # Errors
/// [`VerdictError`] if `measured` lacks the records of the metric's flow, or holds another kind of
/// records for it.
pub fn sampled(
    metric: &Metric,
    of: FlowWindow,
    run: &Run,
    measured: &Measurements,
) -> Result<(Window, Samples), VerdictError> {
    let samples = samples::samples(metric, of, run, measured)?;
    Ok((samples::window(of, run, measured), samples))
}

/// The asserts of `other`, a run of another scenario, if they can judge `run`: it has the same
/// nodes, and the same flows, each with its name and kind, in the same order.
///
/// # Errors
/// [`Misfit`]: the nodes or the flows differ.
pub fn fits<'r, 'a>(run: &'r Run, other: &'a Run) -> Result<Fitting<'r, 'a>, Misfit> {
    if !run.nodes().keys().eq(other.nodes().keys()) {
        return Err(Misfit::Nodes);
    }
    let flows = |run: &Run| {
        run.traffic()
            .iter()
            .map(|flow| (flow.name().clone(), flow.traffic().kind()))
            .collect::<Vec<_>>()
    };
    if flows(run) != flows(other) {
        return Err(Misfit::Flows);
    }
    Ok(Fitting {
        run,
        asserts: other.asserts(),
    })
}

/// Why another scenario's asserts cannot judge a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Misfit {
    /// Its run's nodes are not the run's.
    #[error("its run's nodes are not the run's")]
    Nodes,
    /// Its flows are not the run's, by name and kind.
    #[error("its flows are not the run's: the same names and kinds, in the same order")]
    Flows,
}

/// Why a run's asserts cannot be judged.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum VerdictError {
    /// The records of a flow an assert measures are missing.
    #[error("the records of flow {0} are missing")]
    NoRecords(FlowName),
    /// A flow's records are not of the kind its asserts measure.
    #[error("the records of flow {0} are not of its kind")]
    OtherRecords(FlowName),
}

/// `n`, a count of a run (samples, bytes, frames, µs), as a float: exact up to 2⁵³.
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "exact to 2^53; counts of a run stay below it"
)]
pub(crate) const fn count_f64(n: u64) -> f64 {
    n as f64
}

/// Whether selector `only` takes `n`: it is `n`, or it is not given and takes every one.
fn picks<T: PartialEq>(only: Option<T>, n: T) -> bool {
    // `move` consumes `n`: taken by value without `T: Copy` (clippy's `needless_pass_by_value`).
    only.is_none_or(move |only| only == n)
}

/// Each event of `kind` among `events` that started in `window`, in time order and by `key` at
/// the same time, with its horizon: when the next with its `key` started, or the window's end.
fn events_in<K: Ord>(
    events: &[PlayedEvent],
    window: Window,
    kind: EventKind,
    key: impl Fn(&PlayedEvent) -> K,
) -> impl Iterator<Item = (&PlayedEvent, Duration)> {
    let mut of_kind: Vec<&PlayedEvent> = events
        .iter()
        .filter(|event| event.played.kind() == kind && window.contains(event.at))
        .collect();
    of_kind.sort_by_key(|event| (event.at, key(event)));
    let horizons: Vec<Duration> = of_kind
        .iter()
        .enumerate()
        .map(|(i, event)| {
            of_kind
                .iter()
                .skip(i.saturating_add(1))
                .find(|next| key(next) == key(event))
                .map_or(window.end, |next| next.at)
        })
        .collect();
    of_kind.into_iter().zip(horizons)
}

#[cfg(test)]
mod tests;
