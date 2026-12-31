// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A comparison's threshold: a bound on one of its statistics, as an assert's threshold is on an
//! aggregation, `ratio >= 1.5`.

use std::fmt;
use std::str::FromStr;

use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use crate::scenario::{Comparison, Inequality};

/// What a comparison estimates of each pair of runs. The text form is its name in a threshold.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Statistic {
    /// The variant's value over the baseline's: a mean of the pairs' logarithms, back from them, so
    /// the geometric mean of their ratios.
    #[strum(to_string = "ratio")]
    Ratio,
    /// The variant's value less the baseline's, in the metric's unit: the mean of the pairs'.
    #[strum(to_string = "difference")]
    Difference,
}

impl TextForm for Statistic {
    const WHAT: &'static str = "statistic";
}

impl Statistic {
    /// The statistic of one pair: the variant's value `a` over, or less, the baseline's `b`.
    #[must_use]
    pub(crate) fn of(self, a: f64, b: f64) -> f64 {
        match self {
            Self::Ratio => a / b,
            Self::Difference => a - b,
        }
    }
}

/// A bound on a statistic of a comparison: `<statistic> <comparison> <number>`, the comparison an
/// `Inequality` (`==` is refused: an interval cannot equal a number), the number finite, and
/// above 0 for a ratio.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct Bound {
    statistic: Statistic,
    inequality: Inequality,
    value: f64,
}

impl Bound {
    /// What it bounds.
    #[must_use]
    pub const fn statistic(self) -> Statistic {
        self.statistic
    }

    /// How.
    #[must_use]
    pub(crate) const fn inequality(self) -> Inequality {
        self.inequality
    }

    /// By what.
    #[must_use]
    pub const fn bound(self) -> f64 {
        self.value
    }

    /// Whether `value`, an end of an interval of the statistic, keeps the bound.
    #[must_use]
    pub(crate) fn holds(self, value: f64) -> bool {
        self.inequality.holds(value, self.value)
    }
}

impl fmt::Display for Bound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} {}", self.statistic, self.inequality, self.value)
    }
}

impl FromStr for Bound {
    type Err = BoundError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || BoundError::Invalid(text.to_owned());
        let at = text.find(['<', '>', '=']).ok_or_else(invalid)?;
        let (statistic, rest) = text.split_at(at);
        let operator_length = rest
            .chars()
            .take_while(|c| matches!(c, '<' | '>' | '='))
            .count();
        let (comparison, bound) = rest.split_at(operator_length);
        let statistic: Statistic = statistic.trim().parse().map_err(BoundError::Statistic)?;
        let comparison: Comparison = comparison.parse().map_err(BoundError::Comparison)?;
        let bound: f64 = bound.trim().parse().map_err(BoundError::Bound)?;
        if !bound.is_finite() {
            return Err(invalid());
        }
        let inequality = comparison
            .inequality()
            .ok_or_else(|| BoundError::Equal(text.to_owned()))?;
        match statistic {
            Statistic::Ratio if bound <= 0.0 => Err(BoundError::RatioAtMostZero(text.to_owned())),
            Statistic::Ratio | Statistic::Difference => Ok(Self {
                statistic,
                inequality,
                value: bound,
            }),
        }
    }
}

impl TryFrom<String> for Bound {
    type Error = BoundError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        text.parse()
    }
}

/// A comparison's threshold that is not `<statistic> <comparison> <number>`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BoundError {
    /// Not of the form at all, or a bound that is not finite.
    #[error(
        "a comparison's threshold is <statistic> <comparison> <finite number>, the statistic ratio \
         or difference: {0:?}"
    )]
    Invalid(String),
    /// Not one of the statistics.
    #[error("in a comparison's threshold")]
    Statistic(#[source] UnknownName),
    /// Not one of the comparisons.
    #[error("in a comparison's threshold")]
    Comparison(#[source] UnknownName),
    /// The bound is not a number.
    #[error("a comparison's threshold's bound")]
    Bound(#[source] std::num::ParseFloatError),
    /// `==`, which an interval never keeps.
    #[error(
        "a comparison's threshold is <, <=, > or >=: an interval is never equal to a number: {0:?}"
    )]
    Equal(String),
    /// A ratio bounded by 0 or less, which every ratio of the metrics' values keeps or none does.
    #[error("a ratio's bound is above 0: {0:?}")]
    RatioAtMostZero(String),
}

#[cfg(test)]
mod tests;
