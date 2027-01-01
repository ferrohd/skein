// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's shared values for tests (feature `test-util`): every crate's tests
//! build node IDs, MACs and durations with these, rather than each with a copy of its own. A value
//! that is not one panics at the test's line (`#[track_caller]`), or fails the build in a `const`.
//! The configuration side keeps its own in its crates: skein-config's and skein-profiles' `testing`
//! and the fixtures Nix writes. [`assert_text_forms`] is the round-trip test of every enum with a
//! text form (ADR-094), and [`logged`] what a test's work logs, as a daemon's or the simulator's
//! log would show it.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tracing::subscriber::NoSubscriber;
use tracing::{Dispatch, Level};
use tracing_subscriber::Layer as _;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::SubscriberExt as _;

use crate::identity::{MacAddress, NodeId};
use crate::name::UnknownName;
use crate::radio::groups::Talkgroup;
use crate::radio::{FreqRange, Khz};

/// Node ID `n`.
///
/// # Panics
/// If `n` is not in [`NodeId::RANGE`] (04 §9): at the caller's line, or as the build evaluates a
/// `const`.
#[track_caller]
#[must_use]
pub const fn node_id(n: u8) -> NodeId {
    match NodeId::new(n) {
        Some(id) => id,
        None => panic!("NodeId must be in NodeId::RANGE"),
    }
}

/// Talkgroup `n`.
///
/// # Panics
/// If `n` is not a talkgroup, 1–16 (04 §9): at the caller's line, or as the build evaluates a
/// `const`.
#[track_caller]
#[must_use]
pub const fn talkgroup(n: u8) -> Talkgroup {
    match Talkgroup::new(n) {
        Some(talkgroup) => talkgroup,
        None => panic!("Talkgroup must be in Talkgroup::RANGE"),
    }
}

/// The frequency range `lo_mhz`–`hi_mhz` MHz, as the plan writes a block (05 §3.2).
///
/// # Panics
/// If `lo_mhz` is above `hi_mhz`, or either is above what `u32` kHz holds (4.29 THz): at the
/// caller's line, or as the build evaluates a `const`.
#[track_caller]
#[must_use]
pub const fn freq_range(lo_mhz: u32, hi_mhz: u32) -> FreqRange {
    match (Khz::checked_from_mhz(lo_mhz), Khz::checked_from_mhz(hi_mhz)) {
        (Some(lo), Some(hi)) if lo_mhz <= hi_mhz => FreqRange::new(lo, hi),
        _ => panic!("a range's bounds must be in order, in MHz below 4.29 THz"),
    }
}

/// The MAC address `text`, in the kernel's text form (`xx:xx:xx:xx:xx:xx`).
///
/// # Panics
/// If `text` is not a MAC address, at the caller's line.
#[track_caller]
#[must_use]
pub fn mac(text: &str) -> MacAddress {
    match text.parse() {
        Ok(mac) => mac,
        Err(e) => panic!("{e}"),
    }
}

/// The network interface at index `n`.
///
/// # Panics
/// If `n` is 0, which names no interface: at the caller's line, or as the build evaluates a
/// `const`.
#[must_use]
#[track_caller]
pub const fn if_index(n: u32) -> crate::radio::IfIndex {
    match std::num::NonZeroU32::new(n) {
        Some(n) => crate::radio::IfIndex::new(n),
        None => panic!("an interface index is never 0"),
    }
}

/// `s` seconds.
///
/// # Panics
/// If `s` is negative, not finite, or too large for a [`Duration`], at the caller's line.
#[track_caller]
#[must_use]
pub fn secs(s: f64) -> Duration {
    match Duration::try_from_secs_f64(s) {
        Ok(d) => d,
        Err(e) => panic!("{s} s: {e}"),
    }
}

/// `t` milliseconds.
#[must_use]
pub const fn ms(t: u64) -> Duration {
    Duration::from_millis(t)
}

/// `n` metres.
///
/// # Panics
/// If `n` is 0, which is no distance: at the caller's line, or as the build evaluates a `const`.
#[track_caller]
#[must_use]
pub const fn metres(n: u64) -> crate::units::Metres {
    match std::num::NonZeroU64::new(n) {
        Some(n) => crate::units::Metres::new(n),
        None => panic!("a distance is at least 1 m"),
    }
}

/// The check every enum with a text form runs in its round-trip test: its variants print as
/// `texts`, in `VARIANTS` order, and each text parses back.
///
/// # Panics
/// If they do not: it is a test's assertion.
pub fn assert_text_forms<T>(texts: &[&str])
where
    T: strum::VariantArray
        + Copy
        + std::fmt::Debug
        + std::fmt::Display
        + PartialEq
        + std::str::FromStr<Err = UnknownName>
        + Into<&'static str>,
{
    let printed: Vec<String> = T::VARIANTS.iter().map(ToString::to_string).collect();
    assert_eq!(printed, texts, "{}", std::any::type_name::<T>());
    for &variant in T::VARIANTS {
        let text: &'static str = variant.into();
        assert_eq!(text, variant.to_string(), "{variant:?}");
        assert_eq!(text.parse::<T>(), Ok(variant), "{variant:?}");
    }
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
