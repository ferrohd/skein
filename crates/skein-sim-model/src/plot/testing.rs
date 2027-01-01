// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Plots built by hand, for the tests that draw them (feature `test-util`): each constructor
//! checks its type's invariant, and a value that breaks it panics at the test's line.

use std::time::Duration;

use super::{Bucket, Distribution, Envelope, EventMark, Marks, Plot, Step, Timeline, View};
use crate::scenario::{Aggregation, Threshold};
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
    /// `marks` on an axis from `from` to `to`, with `infinite` samples and `events`.
    ///
    /// # Panics
    /// If `from` is after `to`, or an infinite sample or an event is off the axis.
    #[track_caller]
    #[must_use]
    pub fn of(
        (from, to): (Duration, Duration),
        marks: Marks,
        infinite: Vec<Duration>,
        events: Vec<EventMark>,
    ) -> Self {
        let on = |t: Duration| from <= t && t <= to;
        assert!(from <= to, "an axis from {from:?} to {to:?}");
        assert!(
            infinite.iter().copied().all(on),
            "an infinite sample off the axis"
        );
        assert!(
            events.iter().all(|event| on(event.at)),
            "an event off the axis"
        );
        Self {
            from,
            to,
            marks,
            infinite,
            events,
        }
    }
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
            "{min:?} ≤ {median:?} ≤ {max:?}"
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
