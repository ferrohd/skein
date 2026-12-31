// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Seeds no mesh ID derives, for the keystream's tests.

use super::Seed;

impl Seed {
    pub(in crate::chan_seq) const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}
