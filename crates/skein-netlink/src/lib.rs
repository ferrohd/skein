// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Skein's netlink requests and their parsing (ADR-178 item 1), moved out of skein-sim's testbed:
//! the generic netlink codec ([`genl`]), batman-adv's dumps ([`batman`]), nl80211's interfaces,
//! stations and wiphys, with their move into a namespace and a channel's `card_max`
//! ([`nl80211`]), the [`Connection`] of each socket and the [`NetlinkError`] of them all. What they
//! read is in skein-common's `radio` vocabulary, converted where a reply enters; a refusal is the
//! kernel's errno, read once ([`GONE`], [`batman::INACTIVE`]).
//!
//! The rust-netlink stack stays behind the crate's own types (`api-dont-leak-types`): a connection
//! is of a [`Protocol`], [`GenericNetlink`] or [`Rtnetlink`], generic netlink's requests go through
//! its [`GenericHandle`], and a foreign error is only ever a source. The public API names these
//! foreign types alone, each for a reason:
//! - rtnetlink's handle, `Connection<Rtnetlink>::handle`, for the EUD links the simulator makes
//!   itself (item 2), until #975 decides whether their requests come here;
//! - rtnetlink's and wl-nl80211's errors, in the `From` conversions of [`NetlinkError`], which
//!   convert and cannot be matched on;
//! - tokio's runtime `Handle` ([`Opened::open`]): the runtime whose reactor a socket registers
//!   with, the workspace's base stack (ADR-081), which the caller chooses;
//! - nix's `Errno`: a refusal is the kernel's errno, matched as a named constant ([`GONE`],
//!   [`batman::INACTIVE`]).
//!
//! The simulator's own netlink stays in skein-sim (item 2): hwsim's family, its radios and its
//! debugfs radar, the namespaces, the EUD links. Port traits stay with their consumers (ADR-175
//! item 6): this crate gives concrete requests and their types. Its `testing` module (feature
//! `test-util`, item 6) gives other crates' tests the recorded replies, their bytes changed, what a
//! test logs, an interface and a socket's error, and `Connection::stand_in` a connection's stand-in.
//! An interface's index is skein-common's `radio::IfIndex`, the one the daemons' cores take.

// Production code reads the kernel's replies and builds its requests with checked access, in every
// module; a test's out-of-range index is its failure report (`allow-indexing-slicing-in-tests`,
// clippy.toml). An attribute, not `[lints]`, which a crate that inherits the workspace's cannot
// add to.
#![warn(clippy::indexing_slicing)]

pub mod batman;
mod connection;
mod error;
pub mod genl;
pub mod nl80211;
pub mod route;
#[cfg(any(test, feature = "test-util"))]
pub mod testing;

pub use self::connection::{
    Connection, GenericHandle, GenericNetlink, NetlinkSocket, Opened, Protocol, Rtnetlink,
};
pub(crate) use self::error::errno;
pub use self::error::{
    ConnectionPanic, ExchangeError, GONE, NetlinkError, NetlinkErrorKind, SocketError,
};

#[cfg(test)]
mod tests;
