// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Plots built by hand, for the tests that draw them (feature `test-util`): each constructor
//! checks its type's invariant, and a value that breaks it panics at the test's line.

use std::time::Duration;

use super::{Bucket, Distribution, Envelope, EventMark, Marks, Plot, Step, Timeline, View};
use crate::scenario::{Aggregation, EventKind, Threshold};
use crate::units::Finite;

impl Plot {
    /// A plot of `view` with `bounds`.
    ///
    /// # Panics
    /// If a bound is `count`'s, which a plot does not draw.
    #[track_caller]
    #[must_use]
    pub fn of(view: View, bounds: Vec<Threshold>) -> Self {
        assert!(
            bounds
                .iter()
                .all(|bound| bound.aggregation() != Aggregation::Count),
            "a plot draws no count's bound"
        );
        Self { view, bounds }
    }
}

impl Timeline {
    /// `marks` on an axis from `start` to `end`, with `infinite` samples, the kind of event the
    /// samples follow, `follows`, and `events`.
    ///
    /// # Panics
    /// If the axis ends before it starts, a mark, an infinite sample or an event is off it, buckets
    /// are out of time order or overlap, or infinite samples are out of time order or there twice.
    /// Points and events may come in any order, as a series and `events.csv` have them.
    #[track_caller]
    #[must_use]
    pub fn of(
        (start, end): (Duration, Duration),
        marks: Marks,
        infinite: Vec<Duration>,
        follows: Option<EventKind>,
        events: Vec<EventMark>,
    ) -> Self {
        assert!(start <= end, "an axis from {start:?} to {end:?}");
        let axis = (start, end);
        match &marks {
            Marks::Points(points) => assert!(
                on_axis(axis, points.iter().map(|&(t, _)| t)),
                "a point off the axis"
            ),
            Marks::Envelope(envelopes) => assert!(
                tiled(axis, envelopes.iter().map(|envelope| envelope.bucket)),
                "a bucket off the axis or overlapping"
            ),
            Marks::Shares(shares) => assert!(
                tiled(axis, shares.iter().map(|share| share.bucket)),
                "a bucket off the axis or overlapping"
            ),
        }
        assert!(
            in_order(axis, infinite.iter().copied())
                && infinite.windows(2).all(|pair| pair[0] != pair[1]),
            "an infinite sample off the axis, out of order or twice"
        );
        assert!(
            on_axis(axis, events.iter().map(|event| event.at)),
            "an event off the axis"
        );
        Self {
            start,
            end,
            marks,
            infinite,
            follows,
            events,
        }
    }
}

/// Whether `times` lie on `axis`, in any order.
fn on_axis((start, end): (Duration, Duration), mut times: impl Iterator<Item = Duration>) -> bool {
    times.all(|t| start <= t && t <= end)
}

/// Whether `times` lie on `axis`, in order.
fn in_order(axis: (Duration, Duration), times: impl Iterator<Item = Duration> + Clone) -> bool {
    on_axis(axis, times.clone()) && times.is_sorted()
}

/// Whether `buckets` lie on `axis`, in order, none overlapping the next: their starts and ends,
/// one after the other, are in order.
fn tiled(axis: (Duration, Duration), buckets: impl Iterator<Item = Bucket> + Clone) -> bool {
    in_order(axis, buckets.flat_map(|bucket| [bucket.start, bucket.end]))
}

impl Bucket {
    /// The bucket `[start, end)`.
    ///
    /// # Panics
    /// If `start` is after `end`.
    #[track_caller]
    #[must_use]
    pub fn of(start: Duration, end: Duration) -> Self {
        assert!(start <= end, "a bucket from {start:?} to {end:?}");
        Self { start, end }
    }
}

impl Envelope {
    /// `bucket`'s samples: their smallest, median and largest.
    ///
    /// # Panics
    /// If they are not in that order.
    #[track_caller]
    #[must_use]
    pub fn of(bucket: Bucket, min: Finite, median: Finite, max: Finite) -> Self {
        assert!(
            min <= median && median <= max,
            "an envelope's smallest, median and largest out of order: {min:?}, {median:?}, {max:?}"
        );
        Self {
            bucket,
            min,
            median,
            max,
        }
    }
}

impl Distribution {
    /// `steps` and `infinite` samples.
    ///
    /// # Panics
    /// If the steps are not by value, or their shares fall.
    #[track_caller]
    #[must_use]
    pub fn of(steps: Vec<Step>, infinite: usize) -> Self {
        assert!(
            steps
                .windows(2)
                .all(|pair| pair[0].value < pair[1].value && pair[0].at_most <= pair[1].at_most),
            "steps by value, their shares rising"
        );
        Self { steps, infinite }
    }
}
