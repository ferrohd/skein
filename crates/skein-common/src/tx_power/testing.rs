// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of the TX power formula's values for other crates' tests (feature `test-util`).

use super::{Antenna, BelowMinimum, ceiling_within};
use crate::regulatory::testing::{TestLimits, power_limits};
use crate::units::{Db, Dbi, Dbm};

/// What the TX power formula gives a request of −1 dBm (A16, ADR-080): the term below the 0 dBm
/// mac80211 sets, for a test that needs a
/// [`DownReason::TxPowerBelowMinimum`](crate::config::DownReason::TxPowerBelowMinimum). Outside
/// this crate the formula takes only a shipped profile's limits ([`ceiling`](super::ceiling)).
///
/// # Panics
/// If the formula took a request of −1 dBm, which A16 refuses whatever the antenna (05 §2.3).
#[track_caller]
#[must_use]
pub fn below_minimum() -> BelowMinimum {
    let Ok(antenna) = Antenna::new(Dbi::ZERO, Db::ZERO) else {
        panic!("0 dBi and 0 dB pass A6")
    };
    let unlimited = power_limits(TestLimits {
        max_eirp: None,
        max_conducted: None,
    });
    match ceiling_within(unlimited, antenna, Some(Dbm::from_whole(-1))) {
        Ok(ceiling) => panic!("−1 dBm is below the minimum: {ceiling:?}"),
        Err(below) => below,
    }
}
