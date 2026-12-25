// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the tests of the verdicts' metrics share.

use skein_common::testing::secs;

use super::{Samples, Window};

/// The window from `start` to `end` s.
pub(super) fn window(start: f64, end: f64) -> Window {
    Window {
        start: secs(start),
        end: secs(end),
    }
}

/// A rate's marks: how many are true, of how many.
pub(super) fn rate(samples: &Samples) -> (usize, usize) {
    match samples {
        Samples::Rate(marks) => (marks.iter().filter(|&&(_, yes)| yes).count(), marks.len()),
        Samples::Series(_) | Samples::Values(_) => panic!("a rate: {samples:?}"),
    }
}

/// No samples.
pub(super) const NONE: [f64; 0] = [];
