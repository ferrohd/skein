// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Physical units. Each unit is its own type so that values cannot be mixed up (AGENTS.md); the
//! arithmetic of the TX power formula (05 §2.3) is added with S1.07.

use std::fmt;
use std::num::NonZeroU64;
use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;

/// A value that is not a finite number (NaN or infinite).
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error("{0} is not a finite number")]
pub struct NonFiniteError(pub f64);

/// A power level in dBm. Always finite.
///
/// The derived ordering is total because NaN and infinities cannot be constructed.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub struct Dbm(f64);

impl Dbm {
    /// Builds a power level from a whole number of dBm (for constants from the plan).
    #[must_use]
    pub const fn from_whole(dbm: i16) -> Self {
        // Lossless: every i16 is exactly representable as f64.
        Self(dbm as f64)
    }

    /// The value in dBm.
    #[must_use]
    pub const fn value(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Dbm {
    type Error = NonFiniteError;

    fn try_from(dbm: f64) -> Result<Self, Self::Error> {
        if dbm.is_finite() {
            Ok(Self(dbm))
        } else {
            Err(NonFiniteError(dbm))
        }
    }
}

impl fmt::Display for Dbm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} dBm", self.0)
    }
}

/// An antenna gain in dBi. Always finite; may be negative (A6 is a regulatory check, not a type rule).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub struct Dbi(f64);

impl Dbi {
    /// The value in dBi.
    #[must_use]
    pub const fn value(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Dbi {
    type Error = NonFiniteError;

    fn try_from(dbi: f64) -> Result<Self, Self::Error> {
        if dbi.is_finite() {
            Ok(Self(dbi))
        } else {
            Err(NonFiniteError(dbi))
        }
    }
}

impl fmt::Display for Dbi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} dBi", self.0)
    }
}

/// A loss in dB (e.g. feed-line loss). Always finite; may be negative (A6 is a regulatory check).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub struct Db(f64);

impl Db {
    /// The value in dB.
    #[must_use]
    pub const fn value(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Db {
    type Error = NonFiniteError;

    fn try_from(db: f64) -> Result<Self, Self::Error> {
        if db.is_finite() {
            Ok(Self(db))
        } else {
            Err(NonFiniteError(db))
        }
    }
}

impl fmt::Display for Db {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} dB", self.0)
    }
}

/// A time in 802.11 time units (1 TU = 1024 µs), as `wpa_supplicant` expects for `beacon_int`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
pub struct TimeUnits(NonZeroU64);

impl TimeUnits {
    /// The number of time units.
    #[must_use]
    pub const fn count(self) -> NonZeroU64 {
        self.0
    }

    /// The same time as a [`Duration`] (saturating at [`Duration::MAX`]).
    #[must_use]
    pub fn as_duration(self) -> Duration {
        Duration::from_micros(self.0.get().saturating_mul(1024))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_finite_values_are_rejected_by_every_unit() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(Dbm::try_from(value).is_err(), "dBm {value}");
            assert!(Dbi::try_from(value).is_err(), "dBi {value}");
            assert!(Db::try_from(value).is_err(), "dB {value}");
        }
    }

    #[test]
    fn negative_gain_and_loss_are_values_not_type_errors() {
        assert_eq!(Dbi::try_from(-1.0).map(Dbi::value), Ok(-1.0));
        assert_eq!(Db::try_from(-0.5).map(Db::value), Ok(-0.5));
    }

    #[test]
    fn beacon_interval_of_200_tu_is_204_8_ms() {
        let tu: TimeUnits = serde_json::from_str("200").expect("200 TU parses");
        assert_eq!(tu.as_duration(), Duration::from_micros(204_800));
        assert!(serde_json::from_str::<TimeUnits>("0").is_err());
    }

    #[test]
    fn json_integers_and_fractions_parse() {
        let whole: Dbm = serde_json::from_str("27").expect("integer dBm parses");
        let half: Dbm = serde_json::from_str("20.5").expect("fractional dBm parses");
        assert_eq!(whole, Dbm::from_whole(27));
        assert!(half > Dbm::from_whole(20) && half < Dbm::from_whole(21));
    }
}
