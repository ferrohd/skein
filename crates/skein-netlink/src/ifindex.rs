// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An interface's index, which netlink names an interface by in its namespace.

use std::num::NonZeroU32;

/// A network interface's index (`ifindex`), as rtnetlink, nl80211 and batman-adv carry it: never 0,
/// which names no interface, as the kernel numbers a namespace's interfaces from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct IfIndex(NonZeroU32);

impl IfIndex {
    /// The interface at `index`, as the kernel gives it; `None` for 0.
    #[must_use]
    pub(crate) const fn new(index: u32) -> Option<Self> {
        match NonZeroU32::new(index) {
            Some(index) => Some(Self(index)),
            None => None,
        }
    }

    /// Its number, as netlink carries it.
    #[must_use]
    pub(crate) const fn get(self) -> u32 {
        self.0.get()
    }
}
