// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The tests' fixtures of the netlink code, for this crate's tests and other crates' (feature
//! `test-util`): an interface as a dump reads it and a socket's error; and the codec's recorded
//! replies, byte mutations and emitted bytes (`genl`'s, exported here). An interface index is
//! skein-common's `testing::if_index`; what a test's work logs, its `testing::logged`.

use std::io;

use skein_common::radio::{Band, IfIndex};

use super::{NetlinkError, NetlinkSocket};
pub use crate::genl::testing::{
    RequestHeader, changed, emitted, header, header_of, recorded, recorded_bytes, reply_of,
};
use crate::nl80211::{Channel, Interface};

/// The error of a socket of `socket` that could not be opened, with `error` as its source: for the
/// tests of errors that carry a netlink error.
#[must_use]
pub const fn socket_error(socket: NetlinkSocket, error: io::Error) -> NetlinkError {
    NetlinkError::socket(socket, error)
}

/// The mesh interface of `band` at `index`, on `channel` if it is on one, as an interface dump reads
/// it: for the tests that need one without a dump.
#[must_use]
pub const fn interface(band: Band, index: IfIndex, channel: Option<Channel>) -> Interface {
    Interface::new(band, index, channel)
}
