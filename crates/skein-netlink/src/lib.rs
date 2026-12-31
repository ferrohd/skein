// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! skein-sim's netlink code, sealed for its move into the crate `skein-netlink` (ADR-178): the
//! generic netlink codec with nl80211's `card_max` ([`genl`]), batman-adv's dumps ([`batman`]),
//! nl80211's interfaces and stations ([`nl80211`]), the [`Connection`] of each socket and the
//! [`NetlinkError`] of them all. What they read is in skein-common's `radio` vocabulary.
//!
//! Its modules (`testbed::genl`, `testbed::batman`, `testbed::metrics::nl80211` and this one's)
//! import std, external crates, skein-common and each other, nothing else of skein-sim. The rest
//! of skein-sim imports them only through the exports here, one by one, a module of exports per
//! module of the set, as the crate will export them; its tests import the set's test helpers
//! through `testing`.

pub mod batman;
mod connection;
mod error;
pub mod genl;
mod ifindex;
pub mod nl80211;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;

pub use self::connection::{Connection, NetlinkSocket, Opened, Protocol};
pub use self::error::{GONE, NetlinkError, refused};
pub(crate) use self::error::{errno, nl80211_refused};
pub use self::genl::NoChannelMax;
pub use self::ifindex::IfIndex;
