// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An aggregation of a metric's samples (ADR-127): the mean, the extremes and the nearest-rank
//! percentiles of numbers, the share of yes among yes-or-no samples, and the count of either.

use crate::scenario::{Aggregation, Percentile};

/// A metric's samples in its window.
#[derive(Debug, Clone, PartialEq)]
pub enum Samples {
    /// Numbers, in the metric's unit; an infinite one never ended (a reroute without recovery).
    Trend(Vec<f64>),
    /// Yes or no: how many of how many were yes.
    Rate {
        /// The samples that were yes.
        yes: u64,
        /// All of them.
        of: u64,
    },
}

impl Samples {
    /// How many there are.
    #[must_use]
    pub fn count(&self) -> u64 {
        match self {
            Self::Trend(values) => u64::try_from(values.len()).unwrap_or(u64::MAX),
            Self::Rate { of, .. } => *of,
        }
    }

    /// `aggregation` of the samples; `None` if there are none, or if it does not apply to them
    /// (the scenario's check refuses that).
    #[must_use]
    pub fn aggregate(&self, aggregation: Aggregation) -> Option<f64> {
        if self.count() == 0 {
            return None;
        }
        match (self, aggregation) {
            (_, Aggregation::Count) => Some(as_f64(self.count())),
            (Self::Rate { yes, of }, Aggregation::Rate) => Some(as_f64(*yes) / as_f64(*of)),
            (Self::Trend(values), Aggregation::Avg) => {
                Some(values.iter().sum::<f64>() / as_f64(self.count()))
            }
            (Self::Trend(values), Aggregation::Min) => values.iter().copied().reduce(f64::min),
            (Self::Trend(values), Aggregation::Max) => values.iter().copied().reduce(f64::max),
            (Self::Trend(values), Aggregation::Med) => nearest_rank(values, Percentile::MEDIAN),
            (Self::Trend(values), Aggregation::Percentile(p)) => nearest_rank(values, p),
            (
                Self::Rate { .. },
                Aggregation::Avg
                | Aggregation::Min
                | Aggregation::Max
                | Aggregation::Med
                | Aggregation::Percentile(_),
            )
            | (Self::Trend(_), Aggregation::Rate) => None,
        }
    }
}

/// The nearest-rank percentile `p` of `values`: the ⌈N·n/100⌉-th smallest.
fn nearest_rank(values: &[f64], p: Percentile) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let index = p.rank(sorted.len()).checked_sub(1)?;
    sorted.get(index).copied()
}

/// `n` as a float, exact for any count of samples a run has (below 2³²).
fn as_f64(n: u64) -> f64 {
    f64::from(u32::try_from(n).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests;
