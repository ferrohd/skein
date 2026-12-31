// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the tests of the verdicts' metrics share.

use skein_common::testing::secs;

use super::{Window, YesNo};

/// The window from `start` to `end` s.
pub(super) fn window(start: f64, end: f64) -> Window {
    Window {
        start: secs(start),
        end: secs(end),
    }
}

/// A rate's marks: how many are true, of how many.
pub(super) fn rate(marks: &YesNo) -> (usize, usize) {
    (
        marks.0.iter().filter(|&&(_, yes)| yes).count(),
        marks.0.len(),
    )
}

/// No samples.
pub(super) const NONE: [f64; 0] = [];
