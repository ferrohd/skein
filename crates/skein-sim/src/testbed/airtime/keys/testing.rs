// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::InstalledKey;

/// Tests clone a key and compare keys, as their [`TemporalKey`](super::TemporalKey)s; production
/// code does neither. Each field named, so a new one fails to compile here.
impl Clone for InstalledKey {
    fn clone(&self) -> Self {
        let Self { id, holder, key } = self;
        Self {
            id: *id,
            holder: *holder,
            key: key.clone(),
        }
    }
}

impl PartialEq for InstalledKey {
    fn eq(&self, other: &Self) -> bool {
        let Self { id, holder, key } = self;
        (*id, *holder, key) == (other.id, other.holder, &other.key)
    }
}

impl Eq for InstalledKey {}
