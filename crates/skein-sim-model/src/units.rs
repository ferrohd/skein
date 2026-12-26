// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The quantities of the simulator: lengths, heights, speeds, coordinates and the parameters of
//! propagation as finite numbers within their ranges, times in seconds, intervals and
//! attenuations. Each is valid by construction: deserializing one runs its check, so the TOML
//! parser reports a bad value of a scenario file at its position.

use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use skein_common::units::Db;
use thiserror::Error;

/// A floating-point value outside the range its quantity allows.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error("{value} is not {rule}")]
pub struct RealError {
    value: f64,
    rule: &'static str,
}

/// A quantity held as a finite `f64` within a range, checked on construction. An optional
/// trailing `lerp`, after its docs, adds `pub(crate) fn lerp(self, to: Self, fraction: f64)`: the
/// quantity a `fraction` of the way from `self` to `to` ([`lerp`]).
macro_rules! real {
    (
        $(#[$doc:meta])* $vis:vis $name:ident, $unit:literal, $rule:literal,
        |$v:ident| $in_range:expr,
        $(#[$lerp_doc:meta])* lerp
    ) => {
        real!($(#[$doc])* $vis $name, $unit, $rule, |$v| $in_range);

        impl $name {
            $(#[$lerp_doc])*
            pub(crate) fn lerp(self, to: Self, fraction: f64) -> Self {
                Self(lerp(self.0, to.0, fraction))
            }
        }
    };
    (
        $(#[$doc:meta])* $vis:vis $name:ident, $unit:literal, $rule:literal,
        |$v:ident| $in_range:expr
    ) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
        #[serde(try_from = "f64")]
        $vis struct $name(f64);

        impl $name {
            /// The value, in its unit.
            #[must_use]
            $vis const fn get(self) -> f64 {
                self.0
            }

            /// A constant of the code; a value out of range fails the build.
            #[expect(
                clippy::allow_attributes,
                reason = "`dead_code` fires only for the quantities without constants: an `expect` would be \
                          unfulfilled for the others"
            )]
            #[allow(dead_code, reason = "generated for every quantity; used by those with constants")]
            pub(crate) const fn constant($v: f64) -> Self {
                assert!($v.is_finite() && $in_range, $rule);
                Self($v)
            }
        }

        impl TryFrom<f64> for $name {
            type Error = RealError;

            fn try_from($v: f64) -> Result<Self, Self::Error> {
                if $v.is_finite() && $in_range {
                    Ok(Self($v))
                } else {
                    Err(RealError { value: $v, rule: $rule })
                }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                if $unit.is_empty() {
                    write!(f, "{}", self.0)
                } else {
                    write!(f, "{} {}", self.0, $unit)
                }
            }
        }
    };
}

real!(
    /// A coordinate in metres, in the scenario's local frame: x east, y north.
    pub(crate) Meters,
    "m",
    "a finite number of metres",
    |v| true,
    /// The coordinate a `fraction` of the way from `self` to `to`.
    lerp
);
real!(
    /// Antenna height above ground, metres.
    pub Height,
    "m",
    "a height of 0 m or more",
    |v| v >= 0.0,
    /// The height a `fraction` of the way from `self` to `to`.
    lerp
);
real!(
    /// Distance between neighbours of a placement, metres.
    pub(crate) Spacing,
    "m",
    "a spacing above 0 m",
    |v| v > 0.0
);
real!(
    /// Speed along a route, km/h.
    pub Speed,
    "km/h",
    "a speed above 0 km/h",
    |v| v > 0.0,
    /// The speed a `fraction` of the way from `self` to `to`.
    lerp
);
real!(
    /// A distance, metres: a route's length.
    pub Distance,
    "m",
    "a distance of 0 m or more",
    |v| v >= 0.0
);
real!(
    /// A latitude on the WGS84 ellipsoid, degrees north.
    pub(crate) Latitude,
    "°",
    "a latitude of -90° to 90°",
    |v| v.abs() <= 90.0
);
real!(
    /// A longitude on the WGS84 ellipsoid, degrees east.
    pub(crate) Longitude,
    "°",
    "a longitude of -180° to 180°",
    |v| v.abs() <= 180.0
);
real!(
    /// Path-loss exponent of a propagation model.
    pub(crate) PathLossExponent,
    "",
    "an exponent above 0",
    |v| v > 0.0
);
real!(
    /// Standard deviation of the shadowing term, dB.
    pub(crate) Shadowing,
    "dB",
    "a standard deviation of 0 dB or more",
    |v| v >= 0.0
);
real!(
    /// A data rate, megabits per second (10⁶ bit/s): a flow's `rate_mbps`.
    pub Rate,
    "Mb/s",
    "a rate above 0 Mb/s",
    |v| v > 0.0
);

/// The value a `fraction` (clamped to 0–1) of the way from `a` to `b`: finite, and between them,
/// so it keeps every range check the two ends passed. `tools/mobility-reference` computes it the
/// same way, operation by operation.
pub(crate) fn lerp(a: f64, b: f64, fraction: f64) -> f64 {
    let f = if fraction.is_nan() {
        0.0
    } else {
        fraction.clamp(0.0, 1.0)
    };
    // Each term is finite; their sum may round past either end, or overflow, but not to NaN.
    (a * (1.0 - f) + b * f).clamp(a.min(b), a.max(b))
}

/// A time in seconds: a finite number, 0 or more. TOML fields `*_s`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct Seconds(Duration);

/// A number of seconds that is negative, not finite, or too large for a `Duration`.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error("{0} is not a number of seconds, 0 or more")]
pub(crate) struct SecondsError(f64);

impl Seconds {
    /// No time.
    pub(crate) const ZERO: Self = Self(Duration::ZERO);
}

impl TryFrom<f64> for Seconds {
    type Error = SecondsError;

    fn try_from(s: f64) -> Result<Self, Self::Error> {
        duration(s, false).map(Self).ok_or(SecondsError(s))
    }
}

impl From<Seconds> for Duration {
    fn from(Seconds(d): Seconds) -> Self {
        d
    }
}

/// `s` seconds, the check of [`Seconds`] and [`PositiveSeconds`]: a `Duration` if `s` is finite,
/// 0 or more and not too large for one, and above 0 if `positive`. `Duration`'s error is dropped:
/// it says only which bound `s` misses, and the caller's error holds `s` itself.
fn duration(s: f64, positive: bool) -> Option<Duration> {
    Duration::try_from_secs_f64(s)
        .ok()
        .filter(|d| !(positive && d.is_zero()))
}

/// A closed interval: `low` to `high`, `low ≤ high`. TOML: `[low, high]`; a fixed value is
/// `[v, v]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(
    try_from = "[T; 2]",
    bound = "T: Deserialize<'de> + PartialOrd + fmt::Debug"
)]
pub struct Interval<T> {
    low: T,
    high: T,
}

/// An interval whose low end is above its high end.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("an interval [low, high] needs low ≤ high, got [{low}, {high}]")]
pub struct IntervalError {
    low: String,
    high: String,
}

impl<T: PartialOrd + fmt::Debug> TryFrom<[T; 2]> for Interval<T> {
    type Error = IntervalError;

    fn try_from([low, high]: [T; 2]) -> Result<Self, Self::Error> {
        if low <= high {
            Ok(Self { low, high })
        } else {
            Err(IntervalError {
                low: format!("{low:?}"),
                high: format!("{high:?}"),
            })
        }
    }
}

impl<T: Copy> Interval<T> {
    skein_common::getters! {
        /// The low end.
        pub const fn low(&self) -> T = self.low;
        /// The high end.
        pub const fn high(&self) -> T = self.high;
    }

    /// The same interval with each end converted.
    pub(crate) fn map<U>(self, f: impl Fn(T) -> U) -> Interval<U> {
        Interval {
            low: f(self.low),
            high: f(self.high),
        }
    }
}

/// A time above 0. TOML fields `*_s` that cannot be 0, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "f64")]
pub struct PositiveSeconds(Duration);

/// A number of seconds that is not above 0, or too large for a `Duration`.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error("{0} is not a number of seconds above 0")]
pub struct PositiveSecondsError(f64);

impl PositiveSeconds {
    skein_common::getters! {
        /// The time.
        pub const fn get(self) -> Duration = self.0;
    }
}

impl TryFrom<f64> for PositiveSeconds {
    type Error = PositiveSecondsError;

    fn try_from(s: f64) -> Result<Self, Self::Error> {
        duration(s, true).map(Self).ok_or(PositiveSecondsError(s))
    }
}

impl From<PositiveSeconds> for Duration {
    fn from(PositiveSeconds(d): PositiveSeconds) -> Self {
        d
    }
}

/// A degraded link's extra loss, above 0 dB (`attenuation_db`, ADR-107), in the hundredths of a
/// decibel of `skein-common`'s units; a finer value rounds down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "f64")]
pub struct Attenuation(Db);

/// An attenuation that is not above 0 dB once rounded to a hundredth, or not finite.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error("{0} is not an attenuation above 0 dB")]
pub struct AttenuationError(f64);

impl Attenuation {
    skein_common::getters! {
        /// The loss.
        pub(crate) const fn get(self) -> Db = self.0;
    }
}

impl TryFrom<f64> for Attenuation {
    type Error = AttenuationError;

    fn try_from(db: f64) -> Result<Self, Self::Error> {
        Db::try_from(db)
            .ok()
            .filter(|loss| loss.hundredths() > 0)
            .map(Self)
            .ok_or(AttenuationError(db))
    }
}

impl fmt::Display for Attenuation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

#[cfg(test)]
mod tests;
