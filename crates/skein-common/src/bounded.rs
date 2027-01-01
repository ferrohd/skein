// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Numbers in a range that leaves out 0: the one range check of the newtypes that hold a
//! `NonZeroU8` (the channels, the talkgroup, the node ID).

use std::num::NonZeroU8;
use std::ops::RangeInclusive;

/// `n`, if `range` holds it and it is not 0.
pub(crate) const fn nonzero_in(n: u8, range: &RangeInclusive<u8>) -> Option<NonZeroU8> {
    if n >= *range.start() && n <= *range.end() {
        NonZeroU8::new(n)
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
