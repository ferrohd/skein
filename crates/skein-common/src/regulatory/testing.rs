// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Constructors of the profile data's values for other modules' and crates' tests (feature
//! `test-util`): the validator's tests and the L5 reference tables of the TX power formula (05 §6)
//! need power limits no shipped profile has.
//!
//! Production code still makes up no limits: [`PowerLimits`]' own constructor stays private to the
//! profile data, and `checks.test-util-dev-only` keeps this feature to dev-dependencies, so no
//! binary contains this module (owner decision of 2026-12-31, Rust review, #702).

use super::PowerLimits;
use super::profile::{MaxConducted, MaxEirp};
use crate::units::Dbm;

/// Power limits of an EIRP limit `max_eirp` (`maxEirpDbm`) and a conducted-power cap
/// `max_conducted` (`maxConductedDbm`), either absent (05 §2.1).
#[must_use]
pub fn power_limits(max_eirp: Option<Dbm>, max_conducted: Option<Dbm>) -> PowerLimits {
    PowerLimits::new(max_eirp.map(MaxEirp), max_conducted.map(MaxConducted))
}
