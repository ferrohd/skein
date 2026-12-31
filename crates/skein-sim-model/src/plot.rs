// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What each assert's plot in the run's report draws (ADR-135), from its judgement and the run's
//! events: data, which `skein-sim` draws as SVG.
//!
//! - **A series** (numbers, each at its time) is drawn over its window: up to `POINTS_MAX`
//!   samples each as a point, more as `BUCKETS` equal time buckets, each its finite samples'
//!   smallest, median and largest. An infinite sample (a reroute without recovery) is marked at its
//!   time.
//! - **A rate** (yes or no, each at its time) is drawn as its share of yes in each of `BUCKETS`
//!   equal time buckets that holds samples.
//! - **Numbers without a time** (one per node, or per route) are drawn as their empirical
//!   distribution: the share of the samples at most each value; up to `POINTS_MAX` values each a
//!   step, more as `BUCKETS` steps at equally spaced nearest ranks.
//!
//! Every event of the run within a time axis is drawn on it, those of the kind the assert follows
//! marked as such; every threshold but `count`'s is a line at its bound on the value axis.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::records::PlayedEvent;
use crate::scenario::{Aggregation, EventKind, RateAggregation, Threshold, TrendAggregation};
use crate::units::count_f64;
use crate::verdict::{Judged, Judgement, Numbers, YesNo};

/// The most samples a series draws each as a point; more are drawn in buckets. Presentation only,
/// the owner's choice (ADR-135).
pub(crate) const POINTS_MAX: usize = 1000;
/// The equal time buckets of a bucketed series and of a rate, and the steps of a distribution of
/// more than [`POINTS_MAX`] values. Presentation only, the owner's choice (ADR-135): a 1-h run's
/// buckets are 7.2 s.
pub(crate) const BUCKETS: u32 = 500;

/// An assert's plot.
#[derive(Debug, Clone, PartialEq)]
pub struct Plot {
    /// What it draws.
    pub view: View,
    /// The thresholds with a bound on its value axis, in the assert's order: all but `count`'s.
    pub bounds: Vec<Threshold>,
}

/// What a plot draws.
#[derive(Debug, Clone, PartialEq)]
pub enum View {
    /// Samples over the run's time.
    Timeline(Timeline),
    /// The empirical distribution of samples without a time.
    Distribution(Distribution),
}

/// Samples over the run's time.
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    /// Where the time axis starts: the assert's window's start, or its first sample's time if
    /// earlier.
    pub from: Duration,
    /// Where it ends: the window's end, or its last sample's time if later.
    pub to: Duration,
    /// The samples.
    pub marks: Marks,
    /// The time of each infinite sample, once each, in order.
    pub infinite: Vec<Duration>,
    /// The run's events within the axis, in their order.
    pub events: Vec<EventMark>,
}

/// A timeline's samples.
#[derive(Debug, Clone, PartialEq)]
pub enum Marks {
    /// Each finite sample of a series at its time, in its order.
    Points(Vec<(Duration, f64)>),
    /// Each bucket of a series with finite samples.
    Envelope(Vec<Envelope>),
    /// Each bucket of a rate with samples.
    Shares(Vec<Share>),
}

/// One of the `BUCKETS` equal buckets of a timeline: `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bucket {
    /// When it starts.
    pub start: Duration,
    /// When it ends.
    pub end: Duration,
}

/// A bucket's finite samples of a series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Envelope {
    /// The bucket.
    pub bucket: Bucket,
    /// The smallest.
    pub min: f64,
    /// The median, the nearest rank (as `med`).
    pub median: f64,
    /// The largest.
    pub max: f64,
}

/// A bucket's samples of a rate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Share {
    /// The bucket.
    pub bucket: Bucket,
    /// The share of them that were yes.
    pub yes: f64,
}

/// An event on a timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventMark {
    /// When it started.
    pub at: Duration,
    /// Its kind.
    pub kind: EventKind,
    /// Whether it is of the kind the assert's samples follow.
    pub followed: bool,
}

/// The empirical distribution of samples without a time.
#[derive(Debug, Clone, PartialEq)]
pub struct Distribution {
    /// Each step: a finite value, and the share of all the samples that are at most it; by value.
    pub steps: Vec<(f64, f64)>,
    /// How many samples were infinite: the steps end below 1 by their share.
    pub infinite: usize,
}

/// The plot of `judgement`, with `events`, the run's events as played; `None` if it had no
/// samples.
#[must_use]
pub fn plot(judgement: &Judgement<'_>, events: &[PlayedEvent]) -> Option<Plot> {
    if judgement.count() == 0 {
        return None;
    }
    let timeline = |times: &mut dyn Iterator<Item = Duration>| {
        times.fold(
            (judgement.window.start(), judgement.window.end()),
            |(from, to), t| (from.min(t), to.max(t)),
        )
    };
    let view = match &judgement.judged {
        Judged::Trend {
            metric,
            samples: Numbers::Series(points),
        } => {
            let (from, to) = timeline(&mut points.iter().map(|&(t, _)| t));
            let mut infinite: Vec<Duration> = points
                .iter()
                .filter(|(_, value)| value.is_infinite())
                .map(|&(t, _)| t)
                .collect();
            infinite.sort_unstable();
            infinite.dedup();
            let finite = points
                .iter()
                .copied()
                .filter(|(_, value)| value.is_finite());
            let marks = if points.len() <= POINTS_MAX {
                Marks::Points(finite.collect())
            } else {
                Marks::Envelope(envelopes(finite, from, to))
            };
            View::Timeline(Timeline {
                from,
                to,
                marks,
                infinite,
                events: event_marks(metric.follows(), events, from, to),
            })
        }
        Judged::Rate {
            samples: YesNo(marks),
            ..
        } => {
            let (from, to) = timeline(&mut marks.iter().map(|&(t, _)| t));
            View::Timeline(Timeline {
                from,
                to,
                marks: Marks::Shares(shares(marks, from, to)),
                infinite: Vec::new(),
                // A rate's samples follow no event.
                events: event_marks(None, events, from, to),
            })
        }
        Judged::Trend {
            samples: Numbers::Values(values),
            ..
        } => View::Distribution(distribution(values)),
    };
    Some(Plot {
        view,
        bounds: judgement
            .verdicts
            .iter()
            .map(|&(threshold, _)| threshold)
            .filter(|threshold| threshold.aggregation() != Aggregation::Count)
            .collect(),
    })
}

/// Each of `events` within `[from, to]`, marked as followed if it is of the kind the samples
/// follow, `follows`.
fn event_marks(
    follows: Option<EventKind>,
    events: &[PlayedEvent],
    from: Duration,
    to: Duration,
) -> Vec<EventMark> {
    events
        .iter()
        .filter(|event| from <= event.at && event.at <= to)
        .map(|event| EventMark {
            at: event.at,
            kind: event.played.kind(),
            followed: follows == Some(event.played.kind()),
        })
        .collect()
}

/// Which of the [`BUCKETS`] equal buckets of `[from, to)` holds `t`; the last holds `to`.
fn bucket_of(t: Duration, from: Duration, to: Duration) -> u32 {
    let span = to.saturating_sub(from).as_nanos();
    let offset = t.saturating_sub(from).as_nanos();
    let last = BUCKETS.saturating_sub(1);
    offset
        .saturating_mul(u128::from(BUCKETS))
        .checked_div(span)
        .map_or(0, |i| u32::try_from(i).unwrap_or(last).min(last))
}

/// The `i`-th of the [`BUCKETS`] equal buckets of `[from, to)`.
fn bucket(i: u32, from: Duration, to: Duration) -> Bucket {
    let span = to.saturating_sub(from);
    let edge = |i: u32| {
        let offset = span
            .checked_mul(i)
            .and_then(|scaled| scaled.checked_div(BUCKETS))
            .unwrap_or(span);
        from.saturating_add(offset)
    };
    Bucket {
        start: edge(i),
        end: edge(i.saturating_add(1)),
    }
}

/// Each bucket of `[from, to)` that holds some of `points`, with their smallest, median and
/// largest.
fn envelopes(
    points: impl Iterator<Item = (Duration, f64)>,
    from: Duration,
    to: Duration,
) -> Vec<Envelope> {
    let mut by_bucket = BTreeMap::<u32, Vec<f64>>::new();
    for (t, value) in points {
        by_bucket
            .entry(bucket_of(t, from, to))
            .or_default()
            .push(value);
    }
    by_bucket
        .into_iter()
        .filter_map(|(i, values)| {
            let samples = Numbers::Values(values);
            Some(Envelope {
                bucket: bucket(i, from, to),
                min: samples.aggregate(TrendAggregation::Min)?,
                median: samples.aggregate(TrendAggregation::Med)?,
                max: samples.aggregate(TrendAggregation::Max)?,
            })
        })
        .collect()
}

/// Each bucket of `[from, to)` that holds some of `marks`, with their share of yes (as `rate`).
fn shares(marks: &[(Duration, bool)], from: Duration, to: Duration) -> Vec<Share> {
    let mut by_bucket = BTreeMap::<u32, Vec<(Duration, bool)>>::new();
    for &(t, yes) in marks {
        by_bucket
            .entry(bucket_of(t, from, to))
            .or_default()
            .push((t, yes));
    }
    by_bucket
        .into_iter()
        .filter_map(|(i, marks)| {
            Some(Share {
                bucket: bucket(i, from, to),
                yes: YesNo(marks).aggregate(RateAggregation::Rate)?,
            })
        })
        .collect()
}

/// The empirical distribution of `values`.
fn distribution(values: &[f64]) -> Distribution {
    let mut finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    finite.sort_by(f64::total_cmp);
    let all = values.len();
    let count = |n: usize| count_f64(u64::try_from(n).unwrap_or(u64::MAX));
    // The share of all the samples at most the value at each rank, from 1.
    let at_rank = |rank: usize| {
        let value = finite.get(rank.saturating_sub(1)).copied()?;
        let at_most = finite.partition_point(|&v| v <= value);
        Some((value, count(at_most) / count(all)))
    };
    let mut steps: Vec<(f64, f64)> = if finite.len() <= POINTS_MAX {
        (1..=finite.len()).filter_map(at_rank).collect()
    } else {
        // The k-th step at the nearest rank of k/BUCKETS: ⌈k·n/BUCKETS⌉.
        let buckets = usize::try_from(BUCKETS).unwrap_or(usize::MAX);
        (1..=buckets)
            .filter_map(|k| at_rank(k.checked_mul(finite.len())?.div_ceil(buckets)))
            .collect()
    };
    steps.dedup_by(|later, earlier| later.0.total_cmp(&earlier.0).is_eq());
    Distribution {
        steps,
        infinite: all.saturating_sub(finite.len()),
    }
}

#[cfg(test)]
mod tests;
