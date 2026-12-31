// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The airtime's units (ADR-112): lengths in octets, as 802.11 counts a frame's, and the run's
//! seconds, which the airtime counts frames in. Each has only the arithmetic the airtime needs,
//! saturating, so a result never depends on the build profile's overflow checks.

use std::num::NonZeroU64;
use std::time::Duration;

/// Bits in an octet.
const BITS_PER_OCTET: u64 = 8;

/// A length in octets: a frame's, its FCS's, an ACK's, or a sum of frames'.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(crate) struct Octets(u64);

impl Octets {
    /// `octets` octets.
    #[must_use]
    pub(crate) const fn new(octets: u64) -> Self {
        Self(octets)
    }

    /// How many.
    #[must_use]
    pub(crate) const fn get(self) -> u64 {
        self.0
    }

    /// These and `more`.
    #[must_use]
    pub(crate) const fn saturating_add(self, more: Self) -> Self {
        Self(self.0.saturating_add(more.0))
    }

    /// Their bits.
    #[must_use]
    pub(crate) const fn bits(self) -> u64 {
        self.0.saturating_mul(BITS_PER_OCTET)
    }

    /// Padded to a whole number of `word`s.
    #[must_use]
    pub(crate) const fn padded_to(self, word: NonZeroU64) -> Self {
        Self(self.0.div_ceil(word.get()).saturating_mul(word.get()))
    }
}

impl From<u16> for Octets {
    fn from(octets: u16) -> Self {
        Self(u64::from(octets))
    }
}

/// A second of the run: its n-th, from t = n s to t = n + 1 s, which a frame that starts in it
/// counts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct RunSecond(u64);

impl RunSecond {
    /// The run's first second, from t = 0.
    pub(crate) const FIRST: Self = Self(0);

    /// The second the run's time `at` falls in.
    #[must_use]
    pub(crate) const fn of(at: Duration) -> Self {
        Self(at.as_secs())
    }

    /// When it starts, in the run's time.
    #[must_use]
    pub(crate) const fn start(self) -> Duration {
        Duration::from_secs(self.0)
    }

    /// The second after it.
    #[must_use]
    pub(crate) const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }

    /// It and the seconds after it, up to `end` and without it.
    pub(crate) fn up_to(self, end: Self) -> impl Iterator<Item = Self> {
        (self.0..end.0).map(Self)
    }
}

#[cfg(test)]
mod tests;
