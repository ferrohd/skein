// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Comparisons across runs (ADR-173): T2's dual band against the better single band, T3's fast
//! repair against stock, T12's matrix.
//!
//! A comparison file names its **variants**, each by the scenario its runs ran, and its
//! `[[compare]]` tables. Each table selects a metric's samples as an `[[assert]]` does (checked
//! against every variant it names), takes one aggregation of each run's samples, and compares a
//! variant's runs with each of its baselines' runs:
//!
//! - **A run of a variant:** a run is compared as a run of the variant of its scenario once it
//!   has that variant's nodes, flows (their names and kinds) and duration at its size
//!   ([`Comparisons::fit`], ADR-202): every comparison's window lies within the run, and its flow
//!   has the name and kind it was checked against. Only the proof this gives, [`Comparable`],
//!   takes the comparisons' values of a run.
//! - **One value per run:** the aggregation of the run's samples, as an assert's threshold takes it
//!   (ADR-127); samples are never pooled across runs.
//! - **Pairs by seed:** a run of the variant and a run of the baseline with one seed are a pair,
//!   since the seed draws the same shadowing, places, walks and phases in both (`sim-rng-v1`,
//!   ADR-101). A run without a partner is listed and not judged.
//! - **Two statistics:** the ratio of the variant's value to the baseline's, and their difference.
//!   Each is estimated from the pairs: the mean of the pairs' log-ratios, or of their differences,
//!   with Student's t interval, whose ends are each a one-sided bound at [`CONFIDENCE`]; the ratio's
//!   is that of the geometric mean, back from the logarithms. A pair whose log-ratio or difference
//!   is not finite (a value infinite, or zero for a ratio) has no mean to take, so the pairs' own
//!   values bound it instead: the interval is from the least to the greatest.
//! - **Verdicts:** each threshold (`ratio >= 1.5`, `difference < 0`) holds against a baseline if
//!   the whole interval keeps it, fails if none of it does, and is inconclusive otherwise. Fewer than
//!   [`MIN_PAIRS`] pairs, or a run without samples, give no data. A comparison holds if every
//!   threshold holds against every baseline: the dual band clears 1.5 times each single band, so
//!   the better one. Without thresholds, its statistics are reported.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::non_empty::NonEmpty;
use thiserror::Error;

use crate::records::Measurements;
use crate::scenario::{
    Aggregation, FlowWindow, Metric, MetricRef, NodeCount, RateAggregation, RateMetric,
    RebuildError, Run, Scenario, ScenarioName, TrendAggregation, TrendMetric,
};
use crate::verdict::{self, Misfit, VerdictError};

mod bound;
mod check;
mod judge;
mod names;
mod raw;

pub use bound::{Bound, BoundError, Statistic};
pub use check::{ComparisonsLoadError, InvalidComparisons};
pub use judge::{
    Against, CompareJudgement, CompareVerdict, Estimate, Interval, Method, NoData, Pair, Reason,
    Rounded, RunValues,
};
pub use names::{
    CompareName, CompareNameError, ComparisonName, ComparisonNameError, VariantName,
    VariantNameError,
};

/// The confidence of each end of a comparison's interval: a one-sided bound at 95 %, so the
/// interval is a two-sided 90 % one, as non-inferiority is judged (owner decision, ADR-173).
pub const CONFIDENCE: f64 = 0.95;

/// The fewest pairs a comparison is judged on; fewer give no data (owner decision, ADR-173).
pub const MIN_PAIRS: usize = 3;

/// A valid comparison file: its variants, each with its scenario loaded, and its comparisons.
#[derive(Debug, Clone)]
pub struct Comparisons {
    name: ComparisonName,
    variants: BTreeMap<VariantName, Variant>,
    compares: NonEmpty<Compare>,
}

impl Comparisons {
    /// Its name, which names its report's directory.
    #[must_use]
    pub const fn name(&self) -> &ComparisonName {
        &self.name
    }

    /// Its variants, by name.
    #[must_use]
    pub const fn variants(&self) -> &BTreeMap<VariantName, Variant> {
        &self.variants
    }

    /// Its comparisons, in file order.
    #[must_use]
    pub const fn compares(&self) -> &NonEmpty<Compare> {
        &self.compares
    }

    /// The variant a run of the scenario named `scenario` belongs to: the one of that scenario;
    /// no two variants have one.
    #[must_use]
    pub fn variant_of(&self, scenario: &ScenarioName) -> Option<(&VariantName, &Variant)> {
        self.variants
            .iter()
            .find(|(_, variant)| variant.scenario.name() == scenario)
    }

    /// `run`, of `size` nodes (its recorded size), as a run of the variant of its scenario: it has
    /// the nodes, flows and duration of the variant's run of that size, which every comparison
    /// that names the variant was checked against.
    ///
    /// # Errors
    /// [`Incomparable`]: its scenario is no variant's, the variant's scenario has no run of
    /// `size`, or the variant's run of `size` is unlike `run`.
    pub fn fit<'c, 'r>(
        &'c self,
        run: &'r Run,
        size: NodeCount,
    ) -> Result<Comparable<'c, 'r>, Incomparable> {
        let (variant, of) = self
            .variant_of(run.name())
            .ok_or_else(|| Incomparable::NoVariant {
                scenario: run.name().clone(),
                comparisons: self.name.clone(),
            })?;
        let expected = of.scenario.recorded_run(size)?;
        let unlike = |source| Incomparable::Unlike {
            variant: variant.clone(),
            source,
        };
        verdict::alike(run, &expected).map_err(|misfit| unlike(Unlike::Fit(misfit)))?;
        if run.duration() != expected.duration() {
            return Err(unlike(Unlike::Duration {
                run: run.duration(),
                variant: expected.duration(),
            }));
        }
        Ok(Comparable {
            comparisons: self,
            variant,
            run,
        })
    }
}

/// A run the comparisons can compare, as a run of a variant: of the variant's scenario, with the
/// nodes, flows and duration of its run of that size. Only [`Comparisons::fit`] makes one, and only
/// one gives the comparisons' values of its run ([`Self::values`]).
///
/// ```compile_fail,E0451
/// use skein_sim_model::comparison::{Comparable, Comparisons, VariantName};
/// use skein_sim_model::scenario::Run;
///
/// fn forged<'c, 'r>(
///     comparisons: &'c Comparisons,
///     variant: &'c VariantName,
///     run: &'r Run,
/// ) -> Comparable<'c, 'r> {
///     Comparable { comparisons, variant, run }
/// }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Comparable<'c, 'r> {
    comparisons: &'c Comparisons,
    variant: &'c VariantName,
    run: &'r Run,
}

impl<'c, 'r> Comparable<'c, 'r> {
    /// The run's variant.
    #[must_use]
    pub const fn variant(self) -> &'c VariantName {
        self.variant
    }

    /// The run.
    #[must_use]
    pub const fn run(self) -> &'r Run {
        self.run
    }

    /// What the comparisons measure, in the file's order: the metrics [`Self::values`] reads the
    /// samples of.
    pub fn metrics(self) -> impl Iterator<Item = MetricRef<'c>> {
        self.comparisons.compares.iter().map(Compare::metric)
    }

    /// Each comparison's value of the run, in the file's order, by what it measured, `measured`:
    /// its aggregation of the run's samples in its window (ADR-173); `None` without any.
    ///
    /// # Errors
    /// [`VerdictError`] if `measured` lacks the records of a flow a comparison measures, or holds
    /// another kind of records for it.
    pub fn values(self, measured: &Measurements) -> Result<Vec<Option<f64>>, VerdictError> {
        let value = |compare: &Compare| {
            let (of, run) = (compare.window, self.run);
            Ok(match &compare.taken {
                Taken::Trend {
                    metric,
                    aggregation,
                } => verdict::numbers(metric, of, run, measured)?.aggregate(*aggregation),
                Taken::Rate {
                    metric,
                    aggregation,
                } => verdict::marks(metric, of, run, measured)?.aggregate(*aggregation),
            })
        };
        self.comparisons.compares.iter().map(value).collect()
    }
}

/// Why a run cannot be compared as a run of a variant.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum Incomparable {
    /// Its scenario is no variant's.
    #[error("its scenario {scenario} is no variant's in {comparisons}")]
    NoVariant {
        /// Its scenario.
        scenario: ScenarioName,
        /// The comparisons'.
        comparisons: ComparisonName,
    },
    /// Its variant's scenario has no run of its size.
    #[error(transparent)]
    Size(#[from] RebuildError),
    /// Its variant's run of its size is unlike it.
    #[error("it cannot be compared as a run of variant {variant}")]
    Unlike {
        /// The variant.
        variant: VariantName,
        /// How.
        #[source]
        source: Unlike,
    },
}

/// How a run is unlike its variant's run of its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Unlike {
    /// Its nodes or flows.
    #[error(transparent)]
    Fit(Misfit),
    /// Its duration: each comparison's window was checked against the variant's (ADR-202).
    #[error(
        "it lasted {} s, and the variant's runs last {} s",
        run.as_secs_f64(),
        variant.as_secs_f64()
    )]
    Duration {
        /// The run's.
        run: Duration,
        /// The variant's runs'.
        variant: Duration,
    },
}

/// A variant: the scenario its runs ran, which tells them apart from the other variants' runs.
#[derive(Debug, Clone)]
pub struct Variant {
    file: PathBuf,
    scenario: Scenario,
}

impl Variant {
    /// Its scenario file, as the comparison file names it.
    #[must_use]
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// Its scenario.
    #[must_use]
    pub const fn scenario(&self) -> &Scenario {
        &self.scenario
    }
}

/// A `[[compare]]` table: what it measures and when, the aggregation it takes of each run's
/// samples, the variant it compares with its baselines, and its thresholds.
#[derive(Debug, Clone, PartialEq)]
pub struct Compare {
    name: CompareName,
    taken: Taken,
    window: FlowWindow,
    variant: VariantName,
    baselines: NonEmpty<VariantName>,
    thresholds: Vec<Bound>,
}

impl Compare {
    /// Its name.
    #[must_use]
    pub const fn name(&self) -> &CompareName {
        &self.name
    }

    /// What it measures.
    #[must_use]
    pub const fn metric(&self) -> MetricRef<'_> {
        match &self.taken {
            Taken::Trend { metric, .. } => MetricRef::Trend(metric),
            Taken::Rate { metric, .. } => MetricRef::Rate(metric),
        }
    }

    /// When: the samples of each run in this window, from the run's t = 0.
    #[must_use]
    pub const fn window(&self) -> FlowWindow {
        self.window
    }

    /// What it takes of each run's samples: the run's value.
    #[must_use]
    pub fn aggregation(&self) -> Aggregation {
        match self.taken {
            Taken::Trend { aggregation, .. } => aggregation.into(),
            Taken::Rate { aggregation, .. } => aggregation.into(),
        }
    }

    /// The variant it compares.
    #[must_use]
    pub const fn variant(&self) -> &VariantName {
        &self.variant
    }

    /// What it compares the variant with, each on its own.
    #[must_use]
    pub const fn baselines(&self) -> &NonEmpty<VariantName> {
        &self.baselines
    }

    /// Its thresholds, each judged against each baseline; none if its statistics are only
    /// reported.
    #[must_use]
    pub fn thresholds(&self) -> &[Bound] {
        &self.thresholds
    }
}

impl fmt::Display for Compare {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} of {}{}: {} against ",
            self.name,
            self.aggregation(),
            self.metric(),
            self.window,
            self.variant
        )?;
        for (i, baseline) in self.baselines.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{baseline}")?;
        }
        if self.thresholds.is_empty() {
            return f.write_str(", reported");
        }
        for (i, bound) in self.thresholds.iter().enumerate() {
            f.write_str(if i == 0 { ": " } else { ", " })?;
            write!(f, "{bound}")?;
        }
        Ok(())
    }
}

/// A comparison's metric with the aggregation it takes of each run's samples, one of the metric's
/// nature.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Taken {
    /// Of a metric of numbers.
    Trend {
        /// The metric.
        metric: TrendMetric,
        /// The aggregation.
        aggregation: TrendAggregation,
    },
    /// Of a metric of yes or no.
    Rate {
        /// The metric.
        metric: RateMetric,
        /// The aggregation.
        aggregation: RateAggregation,
    },
}

impl Taken {
    /// `aggregation` of `metric`'s samples.
    ///
    /// # Errors
    /// The aggregation, if it does not apply to the metric's samples.
    pub(crate) fn fit(metric: Metric, aggregation: Aggregation) -> Result<Self, Aggregation> {
        Ok(match metric {
            Metric::Trend(metric) => Self::Trend {
                metric,
                aggregation: aggregation.try_into()?,
            },
            Metric::Rate(metric) => Self::Rate {
                metric,
                aggregation: aggregation.try_into()?,
            },
        })
    }
}

#[cfg(test)]
mod tests;
