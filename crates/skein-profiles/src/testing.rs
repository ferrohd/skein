// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of the profile data's values for other crates' tests (feature `test-util`): the
//! validator's tests and the L5 reference tables of the TX power formula (05 §6) need power limits
//! no shipped profile has.
//!
//! Production code still makes up no limits: [`PowerLimits`]' own constructor stays private to the
//! profile data, and `checks.test-util-dev-only` keeps this feature to dev-dependencies, so no
//! binary contains this module (owner decision of 2026-12-31, Rust review, #702; ADR-200).

use skein_common::units::Dbm;

use super::PowerLimits;
use super::profile::testing::{MaxConducted, MaxEirp};

/// The two limits of a band for a test, each by its name, so that they cannot be swapped, as
/// [`PowerLimits`]' own constructor takes them by their types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestLimits {
    /// The EIRP limit (`maxEirpDbm`, 05 §2.1), if any.
    pub max_eirp: Option<Dbm>,
    /// The conducted-power cap at the card port (`maxConductedDbm`, 05 §2.1), if any.
    pub max_conducted: Option<Dbm>,
}

/// The power limits `limits` names (05 §2.1).
#[must_use]
pub const fn power_limits(limits: TestLimits) -> PowerLimits {
    let TestLimits {
        max_eirp,
        max_conducted,
    } = limits;
    PowerLimits::new(
        match max_eirp {
            Some(dbm) => Some(MaxEirp(dbm)),
            None => None,
        },
        match max_conducted {
            Some(dbm) => Some(MaxConducted(dbm)),
            None => None,
        },
    )
}
