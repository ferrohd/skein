// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a run's random streams and its links are keyed by: the run's [`Seed`] and the pair of nodes
//! of a link.

use std::fmt;

use serde::Deserialize;
use skein_common::config::NodeId;

/// The scenario's seed: every random choice of a run derives from it, so a run repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct Seed(u64);

impl Seed {
    /// The seed.
    #[must_use]
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for Seed {
    fn from(seed: u64) -> Self {
        Self(seed)
    }
}

impl fmt::Display for Seed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Two different nodes, in ID order: a link is the same from either end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Link {
    low: NodeId,
    high: NodeId,
}

impl Link {
    /// The link between `a` and `b`; `None` if they are the same node.
    #[must_use]
    pub(crate) fn new(a: NodeId, b: NodeId) -> Option<Self> {
        match a.cmp(&b) {
            std::cmp::Ordering::Less => Some(Self { low: a, high: b }),
            std::cmp::Ordering::Greater => Some(Self { low: b, high: a }),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// Its two nodes, lower ID first.
    #[must_use]
    pub(crate) const fn nodes(self) -> [NodeId; 2] {
        [self.low, self.high]
    }
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}–{}", self.low, self.high)
    }
}

#[cfg(test)]
mod tests;
