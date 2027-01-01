// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A comparison judged by its runs' values (ADR-173): the runs paired by seed, each statistic
//! estimated from the pairs with its interval, and each threshold's verdict on that interval.

use std::collections::BTreeMap;
use std::fmt;

use skein_common::non_empty::NonEmpty;
use statrs::distribution::{ContinuousCDF, StudentsT};

use super::{Bound, CONFIDENCE, Compare, MIN_PAIRS, Statistic, VariantName};
use crate::ids::Seed;
use crate::scenario::Percentile;
use crate::units::count_f64;

/// Each variant's runs, by seed, each with its value for a comparison: the aggregation of its
/// samples, `None` without samples.
pub type RunValues = BTreeMap<VariantName, BTreeMap<Seed, Option<f64>>>;

impl Compare {
    /// The comparison judged against each of its baselines by its runs' `values`: a variant
    /// without runs has none.
    #[must_use]
    pub fn judge(&self, values: &RunValues) -> CompareJudgement<'_> {
        let none = BTreeMap::new();
        let runs = |variant: &VariantName| values.get(variant).unwrap_or(&none);
        let against = self.baselines.clone().mapped(|baseline| {
            let (pairs, unpaired) = pair(
                (&self.variant, runs(&self.variant)),
                (&baseline, runs(&baseline)),
            );
            let missing = without_samples(
                (&self.variant, runs(&self.variant)),
                (&baseline, runs(&baseline)),
            );
            let estimated = |statistic| match &missing {
                Some(no_data) => Err(no_data.clone()),
                None => estimate(statistic, &pairs),
            };
            let (ratio, difference) = (
                estimated(Statistic::Ratio),
                estimated(Statistic::Difference),
            );
            let verdicts = self
                .thresholds
                .iter()
                .map(|&bound| {
                    let estimate = match bound.statistic() {
                        Statistic::Ratio => &ratio,
                        Statistic::Difference => &difference,
                    };
                    (bound, CompareVerdict::of(bound, estimate))
                })
                .collect();
            Against {
                baseline,
                pairs,
                unpaired,
                ratio,
                difference,
                verdicts,
            }
        });
        CompareJudgement {
            compare: self,
            against,
        }
    }
}

/// A comparison, judged against each of its baselines.
#[derive(Debug, Clone, PartialEq)]
pub struct CompareJudgement<'c> {
    /// The comparison.
    pub compare: &'c Compare,
    /// Against each baseline, in the comparison's order.
    pub against: NonEmpty<Against>,
}

impl CompareJudgement<'_> {
    /// Whether every threshold held against every baseline; one without thresholds holds.
    #[must_use]
    pub fn held(&self) -> bool {
        self.against.iter().all(|against| {
            against
                .verdicts
                .iter()
                .all(|(_, verdict)| matches!(verdict, CompareVerdict::Pass))
        })
    }
}

/// A comparison against one baseline: the pairs, each statistic's estimate, each threshold's
/// verdict.
#[derive(Debug, Clone, PartialEq)]
pub struct Against {
    /// The baseline.
    pub baseline: VariantName,
    /// The seeds both have a run of, each with both runs' values, in seed order.
    pub pairs: Vec<Pair>,
    /// The runs whose seed the other has no run of, with their variant, in seed order: listed and
    /// not judged.
    pub unpaired: Vec<(VariantName, Seed)>,
    /// The ratio's estimate.
    pub(crate) ratio: Result<Estimate, NoData>,
    /// The difference's estimate.
    pub(crate) difference: Result<Estimate, NoData>,
    /// Each threshold, in the comparison's order, with its verdict.
    pub verdicts: Vec<(Bound, CompareVerdict)>,
}

impl Against {
    /// The estimate of `statistic`.
    #[must_use]
    pub const fn estimate(&self, statistic: Statistic) -> &Result<Estimate, NoData> {
        match statistic {
            Statistic::Ratio => &self.ratio,
            Statistic::Difference => &self.difference,
        }
    }
}

/// A run of the variant and one of the baseline with one seed, with their values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pair {
    /// Their seed.
    pub seed: Seed,
    /// The variant's run's value; `None` without samples.
    pub variant: Option<f64>,
    /// The baseline's.
    pub baseline: Option<f64>,
}

impl Pair {
    /// Its `statistic`, if both runs have a value.
    #[must_use]
    pub fn statistic(self, statistic: Statistic) -> Option<f64> {
        Some(statistic.of(self.variant?, self.baseline?))
    }
}

/// A statistic estimated from the pairs, by how: each way has its own point and interval.
///
/// Only the comparison's judgement makes one: each variant is `#[non_exhaustive]`, so no other
/// crate builds one whose fields disagree (more undefined pairs than pairs, a median that is not a
/// number).
///
/// ```compile_fail,E0639
/// use skein_sim_model::comparison::{Estimate, Statistic};
///
/// let forged = Estimate::Undefined {
///     statistic: Statistic::Ratio,
///     pairs: 3,
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Estimate {
    /// Every pair's log-ratio or difference is finite: their mean, with Student's t interval of
    /// it, each end a one-sided bound at [`CONFIDENCE`]; a ratio's back from the logarithms.
    #[non_exhaustive]
    StudentT {
        /// Which statistic.
        statistic: Statistic,
        /// How many pairs it is estimated from.
        pairs: usize,
        /// The geometric mean of the ratios, or the mean of the differences.
        point: f64,
        /// The interval around it.
        interval: Interval,
    },
    /// A pair's log-ratio or difference is not finite, so there is no mean: the pairs' own values,
    /// those undefined (∞/∞, 0/0, ∞ − ∞) left out, bound it instead. A pair whose value is
    /// undefined leaves every verdict inconclusive.
    #[non_exhaustive]
    EveryPair {
        /// Which statistic.
        statistic: Statistic,
        /// How many pairs it is estimated from.
        pairs: usize,
        /// The pairs whose value is undefined: fewer than `pairs`.
        undecided: usize,
        /// The median of the pairs' values that are defined.
        median: f64,
        /// From the least of them to the greatest.
        range: Interval,
    },
    /// No pair's value is defined: nothing bounds the statistic, and every verdict is
    /// inconclusive.
    #[non_exhaustive]
    Undefined {
        /// Which statistic.
        statistic: Statistic,
        /// How many pairs, each undefined.
        pairs: usize,
    },
}

impl Estimate {
    /// Which statistic it estimates.
    #[must_use]
    pub const fn statistic(self) -> Statistic {
        match self {
            Self::StudentT { statistic, .. }
            | Self::EveryPair { statistic, .. }
            | Self::Undefined { statistic, .. } => statistic,
        }
    }

    /// The point estimate: the mean, or the median of the pairs' own values; none if no pair's
    /// value is defined.
    #[must_use]
    pub const fn point(self) -> Option<f64> {
        match self {
            Self::StudentT { point, .. } => Some(point),
            Self::EveryPair { median, .. } => Some(median),
            Self::Undefined { .. } => None,
        }
    }

    /// The interval around it: Student's t, or the pairs' own range; none if no pair's value is
    /// defined.
    #[must_use]
    pub const fn interval(self) -> Option<Interval> {
        match self {
            Self::StudentT { interval, .. } => Some(interval),
            Self::EveryPair { range, .. } => Some(range),
            Self::Undefined { .. } => None,
        }
    }

    /// How it was estimated.
    #[must_use]
    pub const fn method(self) -> Method {
        match self {
            Self::StudentT { .. } => Method::StudentT,
            Self::EveryPair { .. } | Self::Undefined { .. } => Method::EveryPair,
        }
    }
}

/// `ratio = 1.83, 90 % interval 1.62 to 2.07 (Student's t, 3 pairs)`; a statistic no pair defines
/// is `NaN`, with no interval.
impl fmt::Display for Estimate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let method = self.method();
        match *self {
            Self::StudentT {
                statistic,
                pairs,
                point,
                interval,
            } => write!(
                f,
                "{statistic} = {}, {} % interval {interval} ({method}, {pairs} pairs)",
                Rounded(point),
                Rounded(two_sided_percent())
            ),
            Self::EveryPair {
                statistic,
                pairs,
                undecided,
                median,
                range,
            } => {
                write!(
                    f,
                    "{statistic} = {}, pairs from {range} ({method}, {pairs} pairs",
                    Rounded(median)
                )?;
                match undecided {
                    0 => f.write_str(")"),
                    _ => write!(f, ", {undecided} undefined)"),
                }
            }
            Self::Undefined { statistic, pairs } => write!(
                f,
                "{statistic} = NaN, no interval ({method}, {pairs} pairs, {pairs} undefined)"
            ),
        }
    }
}

/// An interval of a statistic, its ends included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Interval {
    /// The lower end.
    pub low: f64,
    /// The upper end.
    pub high: f64,
}

impl fmt::Display for Interval {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} to {}", Rounded(self.low), Rounded(self.high))
    }
}

/// How a statistic was estimated from the pairs: an [`Estimate`]'s way, without its values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// [`Estimate::StudentT`].
    StudentT,
    /// [`Estimate::EveryPair`] or, with no pair's value defined, [`Estimate::Undefined`].
    EveryPair,
}

/// The two-sided confidence of Student's t interval in percent: each end leaves out
/// 1 − [`CONFIDENCE`].
fn two_sided_percent() -> f64 {
    (2.0 * CONFIDENCE - 1.0) * 100.0
}

impl Method {
    /// Stable, low-cardinality label: `t` or `every-pair`, the report's `method`.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::StudentT => "t",
            Self::EveryPair => "every-pair",
        }
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StudentT => f.write_str("Student's t"),
            Self::EveryPair => f.write_str("each pair's own, some not finite"),
        }
    }
}

/// Why a comparison has no estimate to judge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoData {
    /// A run had no samples in the window: it measured nothing, so its pair proves nothing.
    NoSamples {
        /// Its variant.
        variant: VariantName,
        /// Its seed.
        seed: Seed,
    },
    /// Fewer pairs with both values than [`MIN_PAIRS`].
    TooFewPairs {
        /// How many.
        pairs: usize,
    },
}

impl fmt::Display for NoData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSamples { variant, seed } => {
                write!(
                    f,
                    "no samples in the window of {variant}'s run of seed {seed}"
                )
            }
            Self::TooFewPairs { pairs } => {
                write!(f, "{pairs} pairs of runs, at least {MIN_PAIRS} needed")
            }
        }
    }
}

/// A threshold's verdict against a baseline, on its statistic's interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareVerdict {
    /// The whole interval keeps the threshold.
    Pass,
    /// None of it does.
    Fail,
    /// Part of it does, or a pair is undefined.
    Inconclusive,
    /// There was no estimate to judge.
    NoData,
}

impl CompareVerdict {
    /// The verdict of `bound` on `estimate`.
    #[must_use]
    pub(crate) fn of(bound: Bound, estimate: &Result<Estimate, NoData>) -> Self {
        let interval = match *estimate {
            Err(_) => return Self::NoData,
            Ok(
                Estimate::StudentT { interval, .. }
                | Estimate::EveryPair {
                    undecided: 0,
                    range: interval,
                    ..
                },
            ) => interval,
            Ok(Estimate::EveryPair { .. } | Estimate::Undefined { .. }) => {
                return Self::Inconclusive;
            }
        };
        match (bound.holds(interval.low), bound.holds(interval.high)) {
            (true, true) => Self::Pass,
            (false, false) => Self::Fail,
            (true, false) | (false, true) => Self::Inconclusive,
        }
    }

    /// Stable, low-cardinality label: `pass`, `fail`, `inconclusive` or `no-data`, the report's
    /// `verdict`.
    #[must_use]
    pub const fn kind(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Fail => "fail",
            Self::Inconclusive => "inconclusive",
            Self::NoData => "no-data",
        }
    }

    /// Why, for `bound` on `estimate`.
    #[must_use]
    pub const fn reason(self, bound: Bound, estimate: &Result<Estimate, NoData>) -> Reason<'_> {
        Reason {
            verdict: self,
            bound,
            estimate,
        }
    }
}

/// Why a threshold got its verdict, as the report writes it: `ratio = 1.83, 90 % interval 1.62 to
/// 2.07 (Student's t, 3 pairs): not >= 2`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reason<'a> {
    verdict: CompareVerdict,
    bound: Bound,
    estimate: &'a Result<Estimate, NoData>,
}

impl fmt::Display for Reason<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (inequality, bound) = (self.bound.inequality(), Rounded(self.bound.bound()));
        let estimate = match self.estimate {
            Ok(estimate) => estimate,
            Err(no_data) => return write!(f, "{no_data}"),
        };
        match self.verdict {
            CompareVerdict::Pass => write!(f, "{estimate}: {inequality} {bound}"),
            CompareVerdict::Fail => write!(f, "{estimate}: not {inequality} {bound}"),
            CompareVerdict::Inconclusive => {
                write!(f, "{estimate}: not all of it {inequality} {bound}")
            }
            CompareVerdict::NoData => f.write_str("no estimate"),
        }
    }
}

/// A number as the report writes a statistic: four significant digits, written out without an
/// exponent; or `inf`, `-inf` or `NaN`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rounded(pub f64);

/// The significant digits of a [`Rounded`] number: presentation only.
const SIGNIFICANT: usize = 4;

impl fmt::Display for Rounded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = self.0;
        // Rounded to SIGNIFICANT digits in scientific notation (`-1.833e-3`), whose digits are then
        // written out around the point their exponent places (`-0.001833`). They stay text: above
        // 1e21 most decimals of SIGNIFICANT digits are no `f64`, and `f64::MAX`'s, 1.798e308, is
        // past every one (#973).
        let scientific = format!("{value:.prec$e}", prec = SIGNIFICANT.saturating_sub(1));
        let parsed = scientific
            .split_once('e')
            .and_then(|(mantissa, exponent)| Some((mantissa, exponent.parse::<i32>().ok()?)));
        let Some((mantissa, exponent)) = parsed.filter(|_| value.is_finite()) else {
            return write!(f, "{value}");
        };
        let unsigned = match mantissa.strip_prefix('-') {
            Some(unsigned) => {
                f.write_str("-")?;
                unsigned
            }
            None => mantissa,
        };
        let digits: String = unsigned.chars().filter(|&c| c != '.').collect();
        write_decimal(f, &digits, exponent)
    }
}

/// Writes `digits`, whose first is at 10^`exponent`, as a decimal without an exponent: zeros place
/// the point, and none ends a fraction. `1833` at 10^-3 is `0.001833`, `2500` at 10^0 is `2.5`,
/// `1235` at 10^5 is `123500`.
fn write_decimal(f: &mut fmt::Formatter<'_>, digits: &str, exponent: i32) -> fmt::Result {
    match usize::try_from(exponent) {
        // Below 1: the point, then a zero for each place before the first digit.
        Err(_) => {
            let zeros = usize::try_from(exponent.saturating_neg().saturating_sub(1)).unwrap_or(0);
            let digits = digits.trim_end_matches('0');
            write!(
                f,
                "0.{digits:0>width$}",
                width = zeros.saturating_add(digits.len())
            )
        }
        // The point after the first `exponent + 1` digits, or zeros up to it.
        Ok(exponent) => {
            let whole = exponent.saturating_add(1);
            match digits.split_at_checked(whole) {
                Some((whole, fraction)) => match fraction.trim_end_matches('0') {
                    "" => f.write_str(whole),
                    fraction => write!(f, "{whole}.{fraction}"),
                },
                None => write!(f, "{digits:0<whole$}"),
            }
        }
    }
}

/// The runs of `a`, a variant's, and `b`, a baseline's, paired by seed; and those with no partner,
/// each with its variant, in seed order.
fn pair(
    (a_name, a): (&VariantName, &BTreeMap<Seed, Option<f64>>),
    (b_name, b): (&VariantName, &BTreeMap<Seed, Option<f64>>),
) -> (Vec<Pair>, Vec<(VariantName, Seed)>) {
    let pairs = a
        .iter()
        .filter_map(|(&seed, &variant)| {
            b.get(&seed).map(|&baseline| Pair {
                seed,
                variant,
                baseline,
            })
        })
        .collect();
    let mut unpaired: Vec<(VariantName, Seed)> = a
        .keys()
        .filter(|seed| !b.contains_key(seed))
        .map(|&seed| (a_name.clone(), seed))
        .chain(
            b.keys()
                .filter(|seed| !a.contains_key(seed))
                .map(|&seed| (b_name.clone(), seed)),
        )
        .collect();
    unpaired.sort_by_key(|&(_, seed)| seed);
    (pairs, unpaired)
}

/// The first run of `a` or `b`, paired or not, without samples: such a run measured nothing, so the
/// comparison proves nothing.
fn without_samples(
    (a_name, a): (&VariantName, &BTreeMap<Seed, Option<f64>>),
    (b_name, b): (&VariantName, &BTreeMap<Seed, Option<f64>>),
) -> Option<NoData> {
    let first = |name: &VariantName, runs: &BTreeMap<Seed, Option<f64>>| {
        runs.iter()
            .find(|(_, value)| value.is_none())
            .map(|(&seed, _)| NoData::NoSamples {
                variant: name.clone(),
                seed,
            })
    };
    first(a_name, a).or_else(|| first(b_name, b))
}

/// `statistic` estimated from the `pairs` with both values; fewer than [`MIN_PAIRS`] of them give no
/// data. [`Compare::judge`] gives no data first for a run without a value, so it estimates from
/// pairs that each have both.
fn estimate(statistic: Statistic, pairs: &[Pair]) -> Result<Estimate, NoData> {
    let values: Vec<(f64, f64)> = pairs
        .iter()
        .filter_map(|pair| Some((pair.variant?, pair.baseline?)))
        .collect();
    if values.len() < MIN_PAIRS {
        return Err(NoData::TooFewPairs {
            pairs: values.len(),
        });
    }
    // Each pair's term of the mean: its log-ratio, or its difference.
    let terms: Vec<f64> = values
        .iter()
        .map(|&(a, b)| match statistic {
            Statistic::Ratio => a.ln() - b.ln(),
            Statistic::Difference => a - b,
        })
        .collect();
    if terms.iter().all(|term| term.is_finite()) {
        Ok(student_t(statistic, &terms))
    } else {
        Ok(every_pair(statistic, &values))
    }
}

/// `statistic` from the pairs' `terms`, all finite, at least [`MIN_PAIRS`] as [`estimate`] checks:
/// their mean, and Student's t interval of it with each end a one-sided bound at [`CONFIDENCE`],
/// back from the logarithms for a ratio.
fn student_t(statistic: Statistic, terms: &[f64]) -> Estimate {
    let n = count_f64(u64::try_from(terms.len()).unwrap_or(u64::MAX));
    let mean = terms.iter().sum::<f64>() / n;
    let variance = terms.iter().map(|term| (term - mean).powi(2)).sum::<f64>() / (n - 1.0);
    let half = t_quantile(n - 1.0) * (variance / n).sqrt();
    let back = |x: f64| match statistic {
        Statistic::Ratio => x.exp(),
        Statistic::Difference => x,
    };
    Estimate::StudentT {
        statistic,
        pairs: terms.len(),
        point: back(mean),
        interval: Interval {
            low: back(mean - half),
            high: back(mean + half),
        },
    }
}

/// Student's t quantile at [`CONFIDENCE`] with `freedom` degrees of freedom, at least 2 (a
/// comparison has at least [`MIN_PAIRS`] pairs).
fn t_quantile(freedom: f64) -> f64 {
    #[expect(
        clippy::expect_used,
        reason = "an invariant: a location of 0, a scale of 1 and at least 2 degrees of freedom are \
                  a distribution's"
    )]
    let t = StudentsT::new(0.0, 1.0, freedom).expect("Student's t with at least 2 degrees");
    t.inverse_cdf(CONFIDENCE)
}

// `t_quantile`'s degrees of freedom, `MIN_PAIRS - 1`, are at least 2.
const _: () = assert!(MIN_PAIRS >= 3);

/// `statistic` from the pairs' own values, `values`, some not finite as terms of a mean: from the
/// least to the greatest of those defined, around their median.
fn every_pair(statistic: Statistic, values: &[(f64, f64)]) -> Estimate {
    let mut defined: Vec<f64> = values
        .iter()
        .map(|&(a, b)| statistic.of(a, b))
        .filter(|value| !value.is_nan())
        .collect();
    defined.sort_by(f64::total_cmp);
    let pairs = values.len();
    let Ok(defined) = NonEmpty::try_from_vec(defined) else {
        return Estimate::Undefined { statistic, pairs };
    };
    // The median's nearest rank among n values is 1 to n (`Percentile::rank`): an index of the
    // list, which the `min` keeps whatever the rank.
    let last = defined.len().saturating_sub(1);
    let index = Percentile::MEDIAN
        .rank(defined.len())
        .saturating_sub(1)
        .min(last);
    Estimate::EveryPair {
        statistic,
        pairs,
        undecided: pairs.saturating_sub(defined.len()),
        median: defined[index],
        range: Interval {
            low: *defined.first(),
            high: *defined.last(),
        },
    }
}

#[cfg(test)]
mod tests;
