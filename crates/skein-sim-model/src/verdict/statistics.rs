// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An aggregation of a metric's samples (ADR-127): the mean, the extremes and the nearest-rank
//! percentiles of numbers, the share of yes among yes-or-no samples, and the count of either.

use std::num::NonZeroUsize;
use std::time::Duration;

use crate::scenario::{Percentile, RateAggregation, TrendAggregation};
use crate::units::{Fraction, count_f64};

/// A trend's samples: numbers in the metric's unit; an infinite one never ended (a reroute without
/// recovery).
#[derive(Debug, Clone, PartialEq)]
pub enum Numbers {
    /// Each at its time.
    Series(Vec<(Duration, f64)>),
    /// With no time of their own: one per node, or per route.
    Values(Vec<f64>),
}

impl Numbers {
    /// How many there are.
    pub(crate) fn count(&self) -> u64 {
        let n = match self {
            Self::Series(points) => points.len(),
            Self::Values(values) => values.len(),
        };
        u64::try_from(n).unwrap_or(u64::MAX)
    }

    /// `aggregation` of the numbers; `None` if there are none.
    #[must_use]
    pub fn aggregate(&self, aggregation: TrendAggregation) -> Option<f64> {
        let numbers: Vec<f64> = match self {
            Self::Series(points) => points.iter().map(|&(_, value)| value).collect(),
            Self::Values(values) => values.clone(),
        };
        let (&first, rest) = numbers.split_first()?;
        let n = count_f64(self.count());
        match aggregation {
            TrendAggregation::Count => Some(n),
            TrendAggregation::Avg => Some(numbers.iter().sum::<f64>() / n),
            TrendAggregation::Min => Some(rest.iter().copied().fold(first, f64::min)),
            TrendAggregation::Max => Some(rest.iter().copied().fold(first, f64::max)),
            TrendAggregation::Med => nearest_rank(&numbers, Percentile::MEDIAN),
            TrendAggregation::Percentile(p) => nearest_rank(&numbers, p),
        }
    }
}

/// A rate's samples: yes or no, each at its time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YesNo(pub(crate) Vec<(Duration, bool)>);

impl YesNo {
    /// How many there are.
    pub(crate) fn count(&self) -> u64 {
        u64::try_from(self.0.len()).unwrap_or(u64::MAX)
    }

    /// `aggregation` of the marks; `None` if there are none.
    #[must_use]
    pub fn aggregate(&self, aggregation: RateAggregation) -> Option<f64> {
        if self.0.is_empty() {
            return None;
        }
        match aggregation {
            RateAggregation::Count => Some(count_f64(self.count())),
            RateAggregation::Rate => {
                let yes = self.0.iter().filter(|&&(_, yes)| yes).count();
                share_of_yes(yes, self.0.len()).map(Fraction::get)
            }
        }
    }
}

/// The share of yes among `all` marks, `yes` of them: the `rate` of a metric's marks, and what a
/// plot draws of each bucket's (`plot::shares`), so the two never differ. `None` without marks, or
/// with more yes than marks.
pub(crate) fn share_of_yes(yes: usize, all: usize) -> Option<Fraction> {
    Fraction::of(yes, NonZeroUsize::new(all)?)
}

/// The nearest-rank percentile `p` of `values`: the ⌈N·n/100⌉-th smallest; `None` if there are
/// none.
fn nearest_rank(values: &[f64], p: Percentile) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let index = p.rank(sorted.len()).checked_sub(1)?;
    sorted.get(index).copied()
}

#[cfg(test)]
mod tests;
