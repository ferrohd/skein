// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::Seconds;

impl Seconds {
    /// The frames counted and missed in the seconds not written, every band's.
    pub(crate) fn counted(&self) -> (u64, u64) {
        self.open
            .values()
            .flat_map(|second| second.channels.values())
            .fold((0, 0), |(frames, missed), channel| {
                (
                    frames.saturating_add(channel.frames),
                    missed.saturating_add(channel.missed),
                )
            })
    }
}
