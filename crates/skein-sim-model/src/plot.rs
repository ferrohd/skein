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
use std::num::NonZeroUsize;
use std::time::Duration;

use crate::records::PlayedEvent;
use crate::scenario::{Aggregation, EventKind, Threshold, TrendAggregation};
use crate::units::{Finite, Fraction};
use crate::verdict::{Judged, Judgement, Numbers, Window, YesNo, share_of_yes};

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
    view: View,
    bounds: Vec<Threshold>,
}

impl Plot {
    /// What it draws.
    #[must_use]
    pub const fn view(&self) -> &View {
        &self.view
    }

    /// The thresholds with a bound on its value axis, in the assert's order: all but `count`'s.
    #[must_use]
    pub fn bounds(&self) -> &[Threshold] {
        &self.bounds
    }
}

/// What a plot draws.
#[derive(Debug, Clone, PartialEq)]
pub enum View {
    /// Samples over the run's time.
    Timeline(Timeline),
    /// The empirical distribution of samples without a time.
    Distribution(Distribution),
}

/// Samples over the run's time, on an axis from `start` to `end` that holds every sample and event
/// it marks. Buckets are in time order and do not overlap, and infinite samples are in time order,
/// once each; points and events keep their own order, which need not be time's (a delay series is
/// in arrival order, `events.csv` has a row once its event is done). The kind of event its samples
/// follow, if they follow one, is the timeline's, so no two marks disagree on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Timeline {
    start: Duration,
    end: Duration,
    marks: Marks,
    infinite: Vec<Duration>,
    follows: Option<EventKind>,
    events: Vec<EventMark>,
}

impl Timeline {
    /// Where the time axis starts: the assert's window's start, or its first sample's time if
    /// earlier.
    #[must_use]
    pub const fn start(&self) -> Duration {
        self.start
    }

    /// Where it ends: the window's end, or its last sample's time if later.
    #[must_use]
    pub const fn end(&self) -> Duration {
        self.end
    }

    /// The samples.
    #[must_use]
    pub const fn marks(&self) -> &Marks {
        &self.marks
    }

    /// The time of each infinite sample, once each, in order.
    #[must_use]
    pub fn infinite(&self) -> &[Duration] {
        &self.infinite
    }

    /// The run's events within the axis, in `events.csv`'s order: each written once done, so a
    /// power event that took a while comes after later ones.
    #[must_use]
    pub fn events(&self) -> &[EventMark] {
        &self.events
    }

    /// The kind of event its samples follow, if they follow one (a reroute's or a route switch's
    /// cause, a radar for a channel move).
    #[must_use]
    pub const fn follows(&self) -> Option<EventKind> {
        self.follows
    }

    /// Whether `event` is of the kind its samples follow.
    #[must_use]
    pub fn follow(&self, event: &EventMark) -> Follow {
        if self.follows == Some(event.kind) {
            Follow::Followed
        } else {
            Follow::Other
        }
    }
}

/// A timeline's samples.
#[derive(Debug, Clone, PartialEq)]
pub enum Marks {
    /// Each finite sample of a series at its time, in its order.
    Points(Vec<(Duration, Finite)>),
    /// Each bucket of a series with finite samples.
    Envelope(Vec<Envelope>),
    /// Each bucket of a rate with samples.
    Shares(Vec<Share>),
}

/// One of the `BUCKETS` equal buckets of a timeline: `[start, end)`, `start ≤ end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bucket {
    start: Duration,
    end: Duration,
}

impl Bucket {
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
}

/// A bucket's finite samples of a series: their smallest, median and largest, in that order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Envelope {
    bucket: Bucket,
    min: Finite,
    median: Finite,
    max: Finite,
}

impl Envelope {
    /// The bucket.
    #[must_use]
    pub const fn bucket(self) -> Bucket {
        self.bucket
    }

    /// The smallest.
    #[must_use]
    pub const fn min(self) -> Finite {
        self.min
    }

    /// The median, the nearest rank (as `med`).
    #[must_use]
    pub const fn median(self) -> Finite {
        self.median
    }

    /// The largest.
    #[must_use]
    pub const fn max(self) -> Finite {
        self.max
    }
}

/// A bucket's samples of a rate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Share {
    /// The bucket.
    pub bucket: Bucket,
    /// The share of them that were yes.
    pub yes: Fraction,
}

/// An event on a timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventMark {
    /// When it started.
    pub at: Duration,
    /// Its kind.
    pub kind: EventKind,
}

/// Whether an event is of the kind a timeline's samples follow ([`Timeline::follow`]), which a
/// plot marks apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    /// Of the kind the samples follow.
    Followed,
    /// Of another kind, or the samples follow none.
    Other,
}

/// The empirical distribution of samples without a time: its steps by value, each at most its
/// share, and how many samples were infinite.
#[derive(Debug, Clone, PartialEq)]
pub struct Distribution {
    steps: Vec<Step>,
    infinite: usize,
}

impl Distribution {
    /// Each step, by value.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// How many samples were infinite: the steps end below 1 by their share.
    #[must_use]
    pub const fn infinite(&self) -> usize {
        self.infinite
    }
}

/// A step of a distribution: a finite value, and the share of all the samples at most it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    /// The value.
    pub value: Finite,
    /// The share of all the samples at most it.
    pub at_most: Fraction,
}

/// The plot of `judgement`, with `events`, the run's events as played; `None` if it had no
/// samples.
#[must_use]
pub fn plot(judgement: &Judgement<'_>, events: &[PlayedEvent]) -> Option<Plot> {
    if judgement.count() == 0 {
        return None;
    }
    let window = judgement.window();
    let view = match &judgement.judged {
        Judged::Trend {
            metric,
            samples: Numbers::Series(points),
        } => {
            let (from, to) = axis(window, points.iter().map(|&(t, _)| t));
            let mut infinite: Vec<Duration> = points
                .iter()
                .filter(|(_, value)| value.is_infinite())
                .map(|&(t, _)| t)
                .collect();
            infinite.sort_unstable();
            infinite.dedup();
            let finite = points
                .iter()
                .filter_map(|&(t, value)| Some((t, Finite::try_from(value).ok()?)));
            let marks = if points.len() <= POINTS_MAX {
                Marks::Points(finite.collect())
            } else {
                Marks::Envelope(envelopes(finite, from, to))
            };
            View::Timeline(Timeline {
                start: from,
                end: to,
                marks,
                infinite,
                follows: metric.follows(),
                events: event_marks(events, from, to),
            })
        }
        Judged::Rate {
            samples: YesNo(marks),
            ..
        } => {
            let (from, to) = axis(window, marks.iter().map(|&(t, _)| t));
            View::Timeline(Timeline {
                start: from,
                end: to,
                marks: Marks::Shares(shares(marks, from, to)),
                infinite: Vec::new(),
                // A rate's samples follow no event.
                follows: None,
                events: event_marks(events, from, to),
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
            .verdicts()
            .iter()
            .map(|&(threshold, _)| threshold)
            .filter(|threshold| threshold.aggregation() != Aggregation::Count)
            .collect(),
    })
}

/// The time axis of samples at `times` in `window`: from the window's start, or the first
/// sample's time if earlier, to its end, or the last's if later.
fn axis(window: Window, times: impl Iterator<Item = Duration>) -> (Duration, Duration) {
    times.fold((window.start(), window.end()), |(from, to), t| {
        (from.min(t), to.max(t))
    })
}

/// Each of `events` within `[from, to]`.
fn event_marks(events: &[PlayedEvent], from: Duration, to: Duration) -> Vec<EventMark> {
    events
        .iter()
        .filter(|event| from <= event.at && event.at <= to)
        .map(|event| EventMark {
            at: event.at,
            kind: event.played.kind(),
        })
        .collect()
}

/// Which of the [`BUCKETS`] equal buckets of `[from, to)` holds `t`: the last whose [`edge`] is at
/// or before it, so the last holds `to`; on an axis of no length, the first.
fn bucket_of(t: Duration, from: Duration, to: Duration) -> u32 {
    let span = to.saturating_sub(from).as_nanos();
    let offset = t.saturating_sub(from).as_nanos();
    let last = BUCKETS.saturating_sub(1);
    // Bucket i starts ⌊span·i / BUCKETS⌋ ns after `from`, at or before `offset` while
    // span·i < (offset + 1)·BUCKETS: for each i up to ⌊((offset + 1)·BUCKETS − 1) / span⌋.
    offset
        .saturating_add(1)
        .saturating_mul(u128::from(BUCKETS))
        .saturating_sub(1)
        .checked_div(span)
        .map_or(0, |i| u32::try_from(i).unwrap_or(last).min(last))
}

/// Where the `i`-th of the [`BUCKETS`] equal buckets of `[from, to)` starts: `span · i / BUCKETS`
/// after `from`, rounded down to a nanosecond. The `BUCKETS`-th is `to`, as is any past it. The one
/// definition of the buckets: [`bucket`] draws them, [`bucket_of`] fills them.
#[expect(
    clippy::expect_used,
    reason = "`BUCKETS` is not 0, and an edge is at most the span, a `Duration`'s nanoseconds: \
              its seconds fit a `u64`, and the rest is under a second"
)]
fn edge(i: u32, from: Duration, to: Duration) -> Duration {
    const NANOS_PER_SECOND: u128 = 1_000_000_000;
    // In nanoseconds, as `bucket_of` counts them: a span is at most about 1.8e28 of them, so times
    // BUCKETS it fits a u128.
    let span = to.saturating_sub(from).as_nanos();
    let nanos = span
        .saturating_mul(u128::from(i.min(BUCKETS)))
        .checked_div(u128::from(BUCKETS))
        .expect("some buckets");
    let offset = Duration::new(
        u64::try_from(nanos / NANOS_PER_SECOND).expect("the seconds of a Duration"),
        u32::try_from(nanos % NANOS_PER_SECOND).expect("under a second"),
    );
    from.saturating_add(offset)
}

/// The `i`-th of the [`BUCKETS`] equal buckets of `[from, to)`: from its [`edge`] to the next.
fn bucket(i: u32, from: Duration, to: Duration) -> Bucket {
    Bucket {
        start: edge(i, from, to),
        end: edge(i.saturating_add(1), from, to),
    }
}

/// Each bucket of `[from, to)` that holds some of `points`, with their smallest, median and
/// largest.
fn envelopes(
    points: impl Iterator<Item = (Duration, Finite)>,
    from: Duration,
    to: Duration,
) -> Vec<Envelope> {
    let mut by_bucket = BTreeMap::<u32, Vec<f64>>::new();
    for (t, value) in points {
        by_bucket
            .entry(bucket_of(t, from, to))
            .or_default()
            .push(value.get());
    }
    by_bucket
        .into_iter()
        .filter_map(|(i, values)| {
            // Each of finite samples, so finite itself.
            let samples = Numbers::Values(values);
            let of = |aggregation| Finite::try_from(samples.aggregate(aggregation)?).ok();
            Some(Envelope {
                bucket: bucket(i, from, to),
                min: of(TrendAggregation::Min)?,
                median: of(TrendAggregation::Med)?,
                max: of(TrendAggregation::Max)?,
            })
        })
        .collect()
}

/// Each bucket of `[from, to)` that holds some of `marks`, with their share of yes (as `rate`).
fn shares(marks: &[(Duration, bool)], from: Duration, to: Duration) -> Vec<Share> {
    // Each bucket's marks that were yes, and all of them.
    let mut by_bucket = BTreeMap::<u32, (usize, usize)>::new();
    for &(t, yes) in marks {
        let (yeses, all) = by_bucket.entry(bucket_of(t, from, to)).or_default();
        *yeses = yeses.saturating_add(usize::from(yes));
        *all = all.saturating_add(1);
    }
    by_bucket
        .into_iter()
        .filter_map(|(i, (yeses, all))| {
            Some(Share {
                bucket: bucket(i, from, to),
                yes: share_of_yes(yeses, all)?,
            })
        })
        .collect()
}

/// The empirical distribution of `values`.
fn distribution(values: &[f64]) -> Distribution {
    let mut finite: Vec<Finite> = values
        .iter()
        .filter_map(|&v| Finite::try_from(v).ok())
        .collect();
    finite.sort_by(|a, b| a.get().total_cmp(&b.get()));
    let all = values.len();
    // The share of all the samples at most the value at each rank, from 1.
    let at_rank = |rank: usize| {
        let value = finite.get(rank.saturating_sub(1)).copied()?;
        let at_most = finite.partition_point(|&v| v <= value);
        Some(Step {
            value,
            at_most: Fraction::of(at_most, NonZeroUsize::new(all)?)?,
        })
    };
    let mut steps: Vec<Step> = if finite.len() <= POINTS_MAX {
        (1..=finite.len()).filter_map(at_rank).collect()
    } else {
        // The k-th step at the nearest rank of k/BUCKETS: ⌈k·n/BUCKETS⌉.
        let buckets = usize::try_from(BUCKETS).unwrap_or(usize::MAX);
        (1..=buckets)
            .filter_map(|k| at_rank(k.checked_mul(finite.len())?.div_ceil(buckets)))
            .collect()
    };
    steps.dedup_by(|later, earlier| later.value.get().total_cmp(&earlier.value.get()).is_eq());
    Distribution {
        steps,
        infinite: all.saturating_sub(finite.len()),
    }
}

#[cfg(any(test, feature = "test-util"))]
pub mod testing;
#[cfg(test)]
mod tests;
