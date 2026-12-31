// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A comparison's threshold: a bound on one of its statistics, as an assert's threshold is on an
//! aggregation, `ratio >= 1.5`.

use std::fmt;
use std::str::FromStr;

use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use crate::scenario::Comparison;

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

/// A bound on a statistic of a comparison: `<statistic> <comparison> <number>`, the number
/// finite, and above 0 for a ratio. `==` is refused: an interval cannot equal a number.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct Bound {
    statistic: Statistic,
    comparison: Comparison,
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
    pub(crate) const fn comparison(self) -> Comparison {
        self.comparison
    }

    /// By what.
    #[must_use]
    pub const fn bound(self) -> f64 {
        self.value
    }

    /// Whether `value`, an end of an interval of the statistic, keeps the bound.
    #[must_use]
    pub(crate) fn holds(self, value: f64) -> bool {
        match self.comparison {
            Comparison::Below => value < self.value,
            Comparison::AtMost => value <= self.value,
            Comparison::Above => value > self.value,
            Comparison::AtLeast => value >= self.value,
            // Refused when parsed.
            Comparison::Equal => false,
        }
    }
}

impl fmt::Display for Bound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} {}", self.statistic, self.comparison, self.value)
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
        match (comparison, statistic) {
            _ if !bound.is_finite() => Err(invalid()),
            (Comparison::Equal, _) => Err(BoundError::Equal(text.to_owned())),
            (_, Statistic::Ratio) if bound <= 0.0 => {
                Err(BoundError::RatioAtMostZero(text.to_owned()))
            }
            (
                Comparison::Below | Comparison::AtMost | Comparison::Above | Comparison::AtLeast,
                Statistic::Ratio | Statistic::Difference,
            ) => Ok(Self {
                statistic,
                comparison,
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
mod tests {
    use rstest::rstest;
    use skein_common::name::assert_text_forms;

    use super::*;

    #[test]
    fn statistics_have_text_forms_that_read_back() {
        assert_text_forms::<Statistic>(&["ratio", "difference"]);
    }

    #[rstest]
    #[case::a_ratio_at_least("ratio >= 1.5", Statistic::Ratio, Comparison::AtLeast, 1.5)]
    #[case::a_difference_below_zero(
        "difference < 0",
        Statistic::Difference,
        Comparison::Below,
        0.0
    )]
    #[case::without_spaces("ratio<=2", Statistic::Ratio, Comparison::AtMost, 2.0)]
    #[case::a_negative_difference("difference > -0.5", Statistic::Difference, Comparison::Above, -0.5)]
    fn a_threshold_reads_its_statistic_comparison_and_bound(
        #[case] text: &str,
        #[case] statistic: Statistic,
        #[case] comparison: Comparison,
        #[case] bound: f64,
    ) {
        let parsed: Bound = text.parse().expect("a threshold");
        assert_eq!(
            (parsed.statistic(), parsed.comparison(), parsed.bound()),
            (statistic, comparison, bound)
        );
        assert_eq!(parsed.to_string().parse::<Bound>(), Ok(parsed));
    }

    #[rstest]
    #[case::no_comparison("ratio 1.5", "invalid")]
    #[case::an_unknown_statistic("mean >= 1", "statistic")]
    #[case::an_unknown_comparison("ratio => 1", "comparison")]
    #[case::not_a_number("ratio >= x", "bound")]
    #[case::infinite("ratio >= inf", "invalid")]
    #[case::equal("difference == 0", "equal")]
    #[case::a_ratio_bound_of_zero("ratio > 0", "ratio-at-most-zero")]
    #[case::a_negative_ratio_bound("ratio < -1", "ratio-at-most-zero")]
    fn a_threshold_that_is_none_is_refused(#[case] text: &str, #[case] expected: &str) {
        let kind = match text.parse::<Bound>() {
            Err(BoundError::Invalid(_)) => "invalid",
            Err(BoundError::Statistic(_)) => "statistic",
            Err(BoundError::Comparison(_)) => "comparison",
            Err(BoundError::Bound(_)) => "bound",
            Err(BoundError::Equal(_)) => "equal",
            Err(BoundError::RatioAtMostZero(_)) => "ratio-at-most-zero",
            Ok(bound) => panic!("{text} read as {bound}"),
        };
        assert_eq!(kind, expected);
    }

    #[rstest]
    #[case::below("difference < 0", -0.1, true)]
    #[case::not_below_at_the_bound("difference < 0", 0.0, false)]
    #[case::at_most_at_the_bound("difference <= 0", 0.0, true)]
    #[case::above("ratio > 1", 1.01, true)]
    #[case::at_least_at_the_bound("ratio >= 1.5", 1.5, true)]
    #[case::at_least_below_it("ratio >= 1.5", 1.49, false)]
    #[case::infinity_is_at_least_any_bound("ratio >= 1.5", f64::INFINITY, true)]
    #[case::nan_keeps_none("ratio >= 1.5", f64::NAN, false)]
    fn a_threshold_holds_for_a_value_its_comparison_keeps(
        #[case] text: &str,
        #[case] value: f64,
        #[case] expected: bool,
    ) {
        let bound: Bound = text.parse().expect("a threshold");
        assert_eq!(bound.holds(value), expected);
    }
}
