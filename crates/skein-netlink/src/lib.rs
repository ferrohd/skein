// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Skein's netlink requests and their parsing (ADR-178 item 1), moved out of skein-sim's testbed:
//! the generic netlink codec with nl80211's wiphys, their move into a namespace and a channel's
//! `card_max` ([`genl`]), batman-adv's dumps ([`batman`]), nl80211's interfaces and stations
//! ([`nl80211`]), the [`Connection`] of each socket and the [`NetlinkError`] of them all. What they
//! read is in skein-common's `radio` vocabulary, converted where a reply enters; a refusal is the
//! kernel's errno, read once ([`GONE`], [`batman::INACTIVE`]).
//!
//! The simulator's own netlink stays in skein-sim (item 2): hwsim's family, its radios and its
//! debugfs radar, the namespaces, the EUD links. Port traits stay with their consumers (ADR-175
//! item 6): this crate gives concrete requests and their types. Its `testing` module (feature
//! `test-util`, item 6) gives other crates' tests the recorded replies, their bytes changed, what a
//! test logs, an interface and a socket's error, and `Connection::stand_in` a connection's stand-in.
//! An interface's index is skein-common's `radio::IfIndex`, the one the daemons' cores take.

pub mod batman;
mod connection;
mod error;
pub mod genl;
pub mod nl80211;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;

pub use self::connection::{Connection, NetlinkSocket, Opened, Protocol};
pub(crate) use self::error::errno;
pub use self::error::{ExchangeError, GONE, NetlinkError, NetlinkErrorKind, SocketError};
pub use self::genl::NoChannelMax;
