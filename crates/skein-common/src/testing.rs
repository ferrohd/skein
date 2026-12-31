// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of this crate's values for tests (feature `test-util`): every crate's tests build
//! node IDs, MACs, durations and A16 results with these, rather than each with a copy of its own.
//! A value that is not one panics at the test's line (`#[track_caller]`), or fails the build in a
//! `const`. [`crate::fixtures`] holds what Nix writes.

use std::time::Duration;

use crate::identity::{MacAddress, NodeId};
use crate::regulatory::PowerLimits;
use crate::tx_power::{self, Antenna, BelowMinimum};
use crate::units::{Db, Dbi, Dbm};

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

/// What the TX power formula gives a request of −1 dBm (A16, ADR-080): the term below the 0 dBm
/// mac80211 sets, for a test that needs a
/// [`DownReason::TxPowerBelowMinimum`](crate::config::DownReason::TxPowerBelowMinimum). Outside
/// this crate the formula takes only a shipped profile's limits ([`tx_power::ceiling`]).
///
/// # Panics
/// If the formula took a request of −1 dBm, which A16 refuses whatever the antenna (05 §2.3).
#[track_caller]
#[must_use]
pub fn below_minimum() -> BelowMinimum {
    let Ok(antenna) = Antenna::new(Dbi::ZERO, Db::ZERO) else {
        panic!("0 dBi and 0 dB pass A6")
    };
    match tx_power::ceiling_within(
        PowerLimits::new(None, None),
        antenna,
        Some(Dbm::from_whole(-1)),
    ) {
        Ok(ceiling) => panic!("−1 dBm is below the minimum: {ceiling:?}"),
        Err(below) => below,
    }
}
