// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a run's random streams and its links are keyed by: the run's [`Seed`], the pair of nodes
//! of a link, and a flow's [`FlowIndex`].

use std::fmt;

use serde::Deserialize;
use skein_common::identity::NodeId;

/// The scenario's seed: every random choice of a run derives from it, so a run repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(transparent)]
pub struct Seed(u64);

impl Seed {
    /// The seed.
    #[must_use]
    pub const fn get(self) -> u64 {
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

/// A flow's index among a scenario's `[[traffic]]` tables, from 0: its nodes' random streams are
/// keyed by it (`sim-rng-v1`, ADR-121), and the testbed's datagram headers name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FlowIndex(u32);

impl FlowIndex {
    /// The index, as a stream's key and a datagram's header write it.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Its position in a list of the run's flows.
    #[must_use]
    pub fn position(self) -> usize {
        // A `u32` fits a `usize` on every target Skein builds for (64 bits).
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

impl From<u32> for FlowIndex {
    fn from(index: u32) -> Self {
        Self(index)
    }
}

impl fmt::Display for FlowIndex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Two different nodes, in ID order: a link is the same from either end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Link {
    low: NodeId,
    high: NodeId,
}

impl Link {
    /// The link between `a` and `b`; `None` if they are the same node.
    #[must_use]
    pub fn new(a: NodeId, b: NodeId) -> Option<Self> {
        match a.cmp(&b) {
            std::cmp::Ordering::Less => Some(Self { low: a, high: b }),
            std::cmp::Ordering::Greater => Some(Self { low: b, high: a }),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// Its two nodes, lower ID first.
    #[must_use]
    pub const fn nodes(self) -> [NodeId; 2] {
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
