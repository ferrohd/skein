// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::{PacketNumber, TemporalKey};

impl PacketNumber {
    /// The packet number of `pn`; `None` from 2^48.
    #[must_use]
    pub(crate) const fn new(pn: u64) -> Option<Self> {
        match pn.to_be_bytes() {
            [0, 0, high @ ..] => Some(Self(high)),
            _ => None,
        }
    }

    /// Its value, below 2^48.
    #[must_use]
    pub(crate) const fn get(self) -> u64 {
        let [pn5, pn4, pn3, pn2, pn1, pn0] = self.0;
        u64::from_be_bytes([0, 0, pn5, pn4, pn3, pn2, pn1, pn0])
    }
}

/// Tests clone a key, which a fake hands out at each read, and compare keys; production code does
/// neither.
impl Clone for TemporalKey {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl PartialEq for TemporalKey {
    fn eq(&self, other: &Self) -> bool {
        let Self(key) = self;
        *key == other.0
    }
}

impl Eq for TemporalKey {}
