// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The tests' fixtures of the netlink code, for this crate's tests and other crates' (feature
//! `test-util`): what a test's work logs, and an interface index; and the codec's recorded replies,
//! byte mutations and emitted bytes (`genl`'s, exported here).

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tracing::subscriber::NoSubscriber;
use tracing::{Dispatch, Level};
use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::SubscriberExt as _;

use skein_common::radio::Band;

use super::{IfIndex, NetlinkError, NetlinkSocket};
pub use crate::genl::testing::{changed, emitted, header, recorded, recorded_bytes, reply_of};
use crate::nl80211::{Channel, Interface};

/// The interface index `index`, which is never 0.
///
/// # Panics
/// If `index` is 0: at the caller's line, or as the build evaluates a `const`.
#[track_caller]
#[must_use]
pub const fn if_index(index: u32) -> IfIndex {
    match IfIndex::new(index) {
        Some(index) => index,
        None => panic!("an interface index is never 0"),
    }
}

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

/// Log lines, written by the subscriber of [`logged`].
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Logs {
    /// The lines, locked, also when a panic poisoned them: a write appends in one step, which a
    /// panic does not cut in half, and that panic is the test's failure report.
    fn lines(&self) -> MutexGuard<'_, Vec<u8>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl io::Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.lines().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What `work` logs at warning level and above, each line with the spans it is in, the spans of
/// level info and above: the lines a daemon's or the simulator's log would show.
pub fn logged(work: impl FnOnce()) -> String {
    logged_from(Level::WARN, work)
}

/// What `work` logs at level `least` and above, as [`logged`] says it.
pub fn logged_from(least: Level, work: impl FnOnce()) -> String {
    let logs = Logs::default();
    let lines = tracing_subscriber::fmt::layer()
        .with_writer({
            let logs = logs.clone();
            move || logs.clone()
        })
        .with_filter(filter_fn(move |line| {
            let least = if line.is_span() { Level::INFO } else { least };
            *line.level() <= least
        }));
    let subscriber = tracing_subscriber::registry().with(lines);
    // tracing keeps whether a callsite is on from when it is first hit, and while a single
    // subscriber is set anywhere, it asks the one of the thread that hits it (tracing-core's
    // `Rebuilder::JustOne`): a callsite another test's thread, which has none, hits first would
    // stay off here too, which libtest's threads do (`cargo test`; nextest runs each test alone).
    // A second subscriber, set while this one is, makes it ask every subscriber set.
    let _second = Dispatch::new(NoSubscriber::default());
    tracing::subscriber::with_default(subscriber, work);
    let bytes = logs.lines();
    String::from_utf8_lossy(&bytes).into_owned()
}
