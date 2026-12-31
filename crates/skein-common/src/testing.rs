// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's shared values for tests (feature `test-util`): every crate's tests
//! build node IDs, MACs and durations with these, rather than each with a copy of its own. A value
//! that is not one panics at the test's line (`#[track_caller]`), or fails the build in a `const`.
//! The configuration side keeps its own in its crates: skein-config's and skein-profiles' `testing`
//! and the fixtures Nix writes.

use std::time::Duration;

use crate::identity::{MacAddress, NodeId};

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
