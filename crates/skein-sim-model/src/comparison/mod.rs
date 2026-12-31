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

use skein_common::non_empty::NonEmpty;

use crate::scenario::{
    Aggregation, FlowWindow, Metric, MetricRef, RateAggregation, RateMetric, Scenario,
    ScenarioName, TrendAggregation, TrendMetric,
};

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

    /// Its metric with what it takes of each run's samples.
    #[must_use]
    pub(crate) const fn taken(&self) -> &Taken {
        &self.taken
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
