// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An aggregation of a metric's samples (ADR-127): the mean, the extremes and the nearest-rank
//! percentiles of numbers, the share of yes among yes-or-no samples, and the count of either.

use std::time::Duration;

use crate::scenario::{Aggregation, Percentile};

/// A metric's samples in its window, each at its time in the run where it has one (ADR-135).
#[derive(Debug, Clone, PartialEq)]
pub enum Samples {
    /// Numbers in the metric's unit, each at its time; an infinite one never ended (a reroute
    /// without recovery).
    Series(Vec<(Duration, f64)>),
    /// Numbers with no time of their own: one per node, or per route.
    Values(Vec<f64>),
    /// Yes or no, each at its time.
    Rate(Vec<(Duration, bool)>),
}

impl Samples {
    /// How many there are.
    #[must_use]
    pub fn count(&self) -> u64 {
        let n = match self {
            Self::Series(points) => points.len(),
            Self::Values(values) => values.len(),
            Self::Rate(marks) => marks.len(),
        };
        u64::try_from(n).unwrap_or(u64::MAX)
    }

    /// The numbers, of a trend; none of a rate.
    fn numbers(&self) -> Vec<f64> {
        match self {
            Self::Series(points) => points.iter().map(|&(_, value)| value).collect(),
            Self::Values(values) => values.clone(),
            Self::Rate(_) => Vec::new(),
        }
    }

    /// `aggregation` of the samples; `None` if there are none, or if it does not apply to them
    /// (the scenario's check refuses that).
    #[must_use]
    pub fn aggregate(&self, aggregation: Aggregation) -> Option<f64> {
        if self.count() == 0 {
            return None;
        }
        let numbers = || self.numbers();
        match (self, aggregation) {
            (_, Aggregation::Count) => Some(as_f64(self.count())),
            (Self::Rate(marks), Aggregation::Rate) => {
                let yes = marks.iter().filter(|&&(_, yes)| yes).count();
                Some(as_f64(u64::try_from(yes).unwrap_or(u64::MAX)) / as_f64(self.count()))
            }
            (Self::Series(_) | Self::Values(_), Aggregation::Avg) => {
                Some(numbers().iter().sum::<f64>() / as_f64(self.count()))
            }
            (Self::Series(_) | Self::Values(_), Aggregation::Min) => {
                numbers().into_iter().reduce(f64::min)
            }
            (Self::Series(_) | Self::Values(_), Aggregation::Max) => {
                numbers().into_iter().reduce(f64::max)
            }
            (Self::Series(_) | Self::Values(_), Aggregation::Med) => {
                nearest_rank(&numbers(), Percentile::MEDIAN)
            }
            (Self::Series(_) | Self::Values(_), Aggregation::Percentile(p)) => {
                nearest_rank(&numbers(), p)
            }
            (
                Self::Rate(_),
                Aggregation::Avg
                | Aggregation::Min
                | Aggregation::Max
                | Aggregation::Med
                | Aggregation::Percentile(_),
            )
            | (Self::Series(_) | Self::Values(_), Aggregation::Rate) => None,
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
