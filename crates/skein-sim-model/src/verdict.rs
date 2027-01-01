// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's asserts judged by what it measured (ADR-127): each assert's samples, from its metric
//! in its window (`samples`), then each of its thresholds on their aggregation ([`Numbers`],
//! [`YesNo`]). A threshold without samples is `no-data`, which fails as a broken one does: a run
//! that measured nothing proves nothing.

use std::fmt;
use std::time::Duration;

use skein_common::non_empty::NonEmpty;
use thiserror::Error;

use crate::records::{Measurements, PlayedEvent};
use crate::scenario::{
    Aggregation, Assert, Bounded, EventKind, FlowName, RateMetric, Run, Threshold, TrafficKind,
    TrendMetric,
};

mod radio;
mod routes;
mod samples;
mod statistics;
#[cfg(test)]
pub(crate) mod test_support;

pub(crate) use samples::{marks, numbers};
pub(crate) use statistics::share_of_yes;
pub use statistics::{Numbers, YesNo};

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

/// An assert, judged: only [`judge`] makes one, so its verdicts are those of its samples. Its fields
/// are the crate's:
///
/// ```compile_fail,E0451
/// use skein_sim_model::scenario::Assert;
/// use skein_sim_model::verdict::{Judgement, Window};
///
/// fn forged<'r>(assert: &'r Assert, window: Window, judged: &Judgement<'r>) -> Judgement<'r> {
///     Judgement { assert, window, ..judged.clone() }
/// }
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Judgement<'r> {
    /// The assert.
    pub(crate) assert: &'r Assert,
    /// Its window in the run, which ends when the measurements do.
    pub(crate) window: Window,
    /// Its metric with its samples in its window, of the metric's nature.
    pub(crate) judged: Judged<'r>,
    /// Each threshold, in the assert's order, with its verdict.
    pub(crate) verdicts: NonEmpty<(Threshold, Verdict)>,
}

/// An assert's metric with its samples, of one nature: numbers of a metric of numbers, yes or no of
/// a metric of yes or no, so no judgement holds samples of the other nature.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Judged<'r> {
    /// A metric whose samples are numbers.
    Trend {
        /// The metric.
        metric: &'r TrendMetric,
        /// Its samples.
        samples: Numbers,
    },
    /// A metric whose samples are yes or no.
    Rate {
        /// The metric.
        metric: &'r RateMetric,
        /// Its samples.
        samples: YesNo,
    },
}

impl<'r> Judgement<'r> {
    /// The assert.
    #[must_use]
    pub const fn assert(&self) -> &'r Assert {
        self.assert
    }

    /// Its window in the run, which ends when the measurements do.
    #[must_use]
    pub const fn window(&self) -> Window {
        self.window
    }

    /// Each threshold, in the assert's order, with its verdict.
    #[must_use]
    pub const fn verdicts(&self) -> &NonEmpty<(Threshold, Verdict)> {
        &self.verdicts
    }

    /// How many samples its metric had in its window.
    #[must_use]
    pub fn count(&self) -> u64 {
        match &self.judged {
            Judged::Trend { samples, .. } => samples.count(),
            Judged::Rate { samples, .. } => samples.count(),
        }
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
    /// The verdict of `threshold` on `value`, its aggregation of the samples; `None` if there were
    /// none.
    #[must_use]
    pub(crate) fn of<A: Copy>(threshold: Threshold<A>, value: Option<f64>) -> Self {
        match value {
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
            let of = assert.window();
            let (judged, verdicts) = match assert.bounded() {
                Bounded::Trend { metric, thresholds } => {
                    let samples = samples::numbers(metric, of, run, measured)?;
                    let verdicts = verdicts(thresholds, |a| samples.aggregate(a));
                    (Judged::Trend { metric, samples }, verdicts)
                }
                Bounded::Rate { metric, thresholds } => {
                    let samples = samples::marks(metric, of, run, measured)?;
                    let verdicts = verdicts(thresholds, |a| samples.aggregate(a));
                    (Judged::Rate { metric, samples }, verdicts)
                }
            };
            Ok(Judgement {
                assert,
                window: samples::window(of, run, measured),
                judged,
                verdicts,
            })
        })
        .collect()
}

/// Each of `thresholds`, as its table writes it, with its verdict on its aggregation of the
/// samples, by `aggregate`.
pub(crate) fn verdicts<A: Copy + Into<Aggregation>>(
    thresholds: &NonEmpty<Threshold<A>>,
    aggregate: impl Fn(A) -> Option<f64>,
) -> NonEmpty<(Threshold, Verdict)> {
    thresholds.mapped_ref(|&threshold| {
        let value = aggregate(threshold.aggregation());
        (threshold.general(), Verdict::of(threshold, value))
    })
}

/// The asserts of `other`, a run of another scenario, if they can judge `run`: it has the same
/// nodes, and the same flows, each with its name and kind, in the same order.
///
/// # Errors
/// [`Misfit`]: the nodes or the flows differ.
pub fn fits<'r, 'a>(run: &'r Run, other: &'a Run) -> Result<Fitting<'r, 'a>, Misfit> {
    alike(run, other).map(|()| Fitting {
        run,
        asserts: other.asserts(),
    })
}

/// Whether `run` and `other` have the same nodes, and the same flows, each with its name and kind,
/// in the same order: what [`fits`] asks of another scenario's run (ADR-127), and a comparison of a
/// variant's run ([`Comparisons::fit`](crate::comparison::Comparisons::fit)). A flow's kind is not
/// the file it writes: a UDP bulk flow passes for a TCP one, and a metric that its file lacks then
/// fails with [`VerdictError::OtherRecords`] when it is sampled, never as a wrong value.
///
/// # Errors
/// [`Misfit`]: the nodes or the flows differ.
pub(crate) fn alike(run: &Run, other: &Run) -> Result<(), Misfit> {
    if !run.nodes().keys().eq(other.nodes().keys()) {
        return Err(Misfit::Nodes);
    }
    if flows(run).eq(flows(other)) {
        Ok(())
    } else {
        Err(Misfit::Flows)
    }
}

/// Each of `run`'s flows by its name and kind, in order: what [`alike`] compares.
fn flows(run: &Run) -> impl Iterator<Item = (&FlowName, TrafficKind)> {
    run.traffic()
        .iter()
        .map(|flow| (flow.name(), flow.traffic().kind()))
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
