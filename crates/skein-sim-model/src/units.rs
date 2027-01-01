// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The quantities of the simulator: lengths, heights, speeds, coordinates and the parameters of
//! propagation as finite numbers within their ranges, times in seconds, intervals and
//! attenuations. Each is valid by construction: deserializing one runs its check, so the TOML
//! parser reports a bad value of a scenario file at its position.

use std::fmt;
use std::num::{NonZeroU64, NonZeroUsize};
use std::time::Duration;

use serde::Deserialize;
use skein_common::units::Db;
use strum::{Display, IntoStaticStr};
use thiserror::Error;

/// A floating-point value outside the range its quantity allows.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error("{value} is not {quantity}")]
pub struct RealError {
    value: f64,
    quantity: Quantity,
}

/// What a floating-point value was to be: a quantity within its range. The text form is the
/// range, as a [`RealError`] writes it; strum's `const_into_str` gives it to `const` code too, so a
/// constant of the code out of its range fails the build with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, IntoStaticStr)]
#[strum(const_into_str)]
pub(crate) enum Quantity {
    /// [`Meters`]: a coordinate.
    #[strum(to_string = "a finite number of metres")]
    Meters,
    /// [`Height`].
    #[strum(to_string = "a height of 0 m or more")]
    Height,
    /// [`Spacing`].
    #[strum(to_string = "a spacing above 0 m")]
    Spacing,
    /// [`Speed`].
    #[strum(to_string = "a speed above 0 km/h")]
    Speed,
    /// [`Distance`].
    #[strum(to_string = "a distance of 0 m or more")]
    Distance,
    /// [`Latitude`].
    #[strum(to_string = "a latitude of -90° to 90°")]
    Latitude,
    /// [`Longitude`].
    #[strum(to_string = "a longitude of -180° to 180°")]
    Longitude,
    /// [`PathLossExponent`].
    #[strum(to_string = "an exponent above 0")]
    PathLossExponent,
    /// [`Shadowing`]: a standard deviation.
    #[strum(to_string = "a standard deviation of 0 dB or more")]
    Shadowing,
    /// [`Rate`].
    #[strum(to_string = "a rate above 0 Mb/s")]
    Rate,
    /// [`Percent`]: a share.
    #[strum(to_string = "a share of 0 % or more")]
    Percent,
    /// [`Fraction`].
    #[strum(to_string = "a fraction of 0 to 1")]
    Fraction,
    /// [`Finite`]: a sample's value.
    #[strum(to_string = "a finite number")]
    Finite,
}

impl Quantity {
    /// Whether `value` is within its range: the one check of each quantity, beside its text.
    const fn admits(self, value: f64) -> bool {
        value.is_finite()
            && match self {
                Self::Meters | Self::Finite => true,
                Self::Height | Self::Distance | Self::Shadowing | Self::Percent => value >= 0.0,
                Self::Spacing | Self::Speed | Self::PathLossExponent | Self::Rate => value > 0.0,
                Self::Latitude => value.abs() <= 90.0,
                Self::Longitude => value.abs() <= 180.0,
                Self::Fraction => value >= 0.0 && value <= 1.0,
            }
    }

    /// `value`, if it is within its range.
    ///
    /// # Errors
    /// [`RealError`] with `value` and this quantity, if it is not.
    const fn check(self, value: f64) -> Result<f64, RealError> {
        if self.admits(value) {
            Ok(value)
        } else {
            Err(RealError {
                value,
                quantity: self,
            })
        }
    }
}

/// A coordinate in metres, in the scenario's local frame: x east, y north.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct Meters(f64);

impl Meters {
    /// `m` metres, if it is a coordinate: the check of every constructor.
    const fn new(m: f64) -> Result<Self, RealError> {
        match Quantity::Meters.check(m) {
            Ok(m) => Ok(Self(m)),
            Err(error) => Err(error),
        }
    }

    /// The value, in its unit.
    #[must_use]
    pub(crate) const fn get(self) -> f64 {
        self.0
    }

    /// The coordinate a `fraction` of the way from `self` to `to`.
    pub(crate) fn lerp(self, to: Self, fraction: f64) -> Self {
        Self(lerp(self.0, to.0, fraction))
    }
}

impl TryFrom<f64> for Meters {
    type Error = RealError;

    fn try_from(m: f64) -> Result<Self, Self::Error> {
        Self::new(m)
    }
}

impl fmt::Display for Meters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} m", self.0)
    }
}

/// Antenna height above ground, metres.
///
/// The field is private, so code outside this module cannot build one unchecked:
///
/// ```compile_fail,E0423
/// use skein_sim_model::units::Height;
///
/// let below_ground = Height(-1.5);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub struct Height(f64);

impl Height {
    /// `m` metres, if it is a height: the check of every constructor.
    const fn new(m: f64) -> Result<Self, RealError> {
        match Quantity::Height.check(m) {
            Ok(m) => Ok(Self(m)),
            Err(error) => Err(error),
        }
    }

    /// The value, in its unit.
    #[must_use]
    pub(crate) const fn get(self) -> f64 {
        self.0
    }

    /// The height a `fraction` of the way from `self` to `to`.
    pub(crate) fn lerp(self, to: Self, fraction: f64) -> Self {
        Self(lerp(self.0, to.0, fraction))
    }
}

impl TryFrom<f64> for Height {
    type Error = RealError;

    fn try_from(m: f64) -> Result<Self, Self::Error> {
        Self::new(m)
    }
}

impl fmt::Display for Height {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} m", self.0)
    }
}

/// Distance between neighbours of a placement, metres.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct Spacing(f64);

impl Spacing {
    /// `m` metres, if it is a spacing: the check of every constructor.
    const fn new(m: f64) -> Result<Self, RealError> {
        match Quantity::Spacing.check(m) {
            Ok(m) => Ok(Self(m)),
            Err(error) => Err(error),
        }
    }

    /// The value, in its unit.
    #[must_use]
    pub(crate) const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Spacing {
    type Error = RealError;

    fn try_from(m: f64) -> Result<Self, Self::Error> {
        Self::new(m)
    }
}

impl fmt::Display for Spacing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} m", self.0)
    }
}

/// Speed along a route, km/h.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct Speed(f64);

impl Speed {
    /// `kmh` km/h, if it is a speed: the check of every constructor.
    const fn new(kmh: f64) -> Result<Self, RealError> {
        match Quantity::Speed.check(kmh) {
            Ok(kmh) => Ok(Self(kmh)),
            Err(error) => Err(error),
        }
    }

    /// The value, in its unit.
    #[must_use]
    pub(crate) const fn get(self) -> f64 {
        self.0
    }

    /// The speed a `fraction` of the way from `self` to `to`.
    pub(crate) fn lerp(self, to: Self, fraction: f64) -> Self {
        Self(lerp(self.0, to.0, fraction))
    }
}

impl TryFrom<f64> for Speed {
    type Error = RealError;

    fn try_from(kmh: f64) -> Result<Self, Self::Error> {
        Self::new(kmh)
    }
}

impl fmt::Display for Speed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} km/h", self.0)
    }
}

/// A distance, metres: a route's length.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct Distance(f64);

impl Distance {
    /// `m` metres, if it is a distance: the check of every constructor.
    const fn new(m: f64) -> Result<Self, RealError> {
        match Quantity::Distance.check(m) {
            Ok(m) => Ok(Self(m)),
            Err(error) => Err(error),
        }
    }

    /// The value, in its unit.
    #[must_use]
    pub(crate) const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Distance {
    type Error = RealError;

    fn try_from(m: f64) -> Result<Self, Self::Error> {
        Self::new(m)
    }
}

impl fmt::Display for Distance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} m", self.0)
    }
}

/// A latitude on the WGS84 ellipsoid, degrees north.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct Latitude(f64);

impl Latitude {
    /// `degrees` north, if it is a latitude: the check of every constructor.
    const fn new(degrees: f64) -> Result<Self, RealError> {
        match Quantity::Latitude.check(degrees) {
            Ok(degrees) => Ok(Self(degrees)),
            Err(error) => Err(error),
        }
    }

    /// The value, in its unit.
    #[must_use]
    pub(crate) const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Latitude {
    type Error = RealError;

    fn try_from(degrees: f64) -> Result<Self, Self::Error> {
        Self::new(degrees)
    }
}

impl fmt::Display for Latitude {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} °", self.0)
    }
}

/// A longitude on the WGS84 ellipsoid, degrees east.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct Longitude(f64);

impl Longitude {
    /// `degrees` east, if it is a longitude: the check of every constructor.
    const fn new(degrees: f64) -> Result<Self, RealError> {
        match Quantity::Longitude.check(degrees) {
            Ok(degrees) => Ok(Self(degrees)),
            Err(error) => Err(error),
        }
    }

    /// The value, in its unit.
    #[must_use]
    pub(crate) const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Longitude {
    type Error = RealError;

    fn try_from(degrees: f64) -> Result<Self, Self::Error> {
        Self::new(degrees)
    }
}

impl fmt::Display for Longitude {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} °", self.0)
    }
}

/// Path-loss exponent of a propagation model.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct PathLossExponent(f64);

impl PathLossExponent {
    /// `exponent`, if it is a path-loss exponent: the check of every constructor.
    const fn new(exponent: f64) -> Result<Self, RealError> {
        match Quantity::PathLossExponent.check(exponent) {
            Ok(exponent) => Ok(Self(exponent)),
            Err(error) => Err(error),
        }
    }

    /// The value, in its unit.
    #[must_use]
    pub(crate) const fn get(self) -> f64 {
        self.0
    }

    /// A constant of the code; a value out of range fails the build.
    pub(crate) const fn constant(exponent: f64) -> Self {
        match Self::new(exponent) {
            Ok(value) => value,
            Err(error) => panic!("{}", error.quantity.into_str()),
        }
    }
}

impl TryFrom<f64> for PathLossExponent {
    type Error = RealError;

    fn try_from(exponent: f64) -> Result<Self, Self::Error> {
        Self::new(exponent)
    }
}

impl fmt::Display for PathLossExponent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Standard deviation of the shadowing term, dB.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct Shadowing(f64);

impl Shadowing {
    /// `db` dB, if it is a shadowing deviation: the check of every constructor.
    const fn new(db: f64) -> Result<Self, RealError> {
        match Quantity::Shadowing.check(db) {
            Ok(db) => Ok(Self(db)),
            Err(error) => Err(error),
        }
    }

    /// The value, in its unit.
    #[must_use]
    pub(crate) const fn get(self) -> f64 {
        self.0
    }

    /// A constant of the code; a value out of range fails the build.
    pub(crate) const fn constant(db: f64) -> Self {
        match Self::new(db) {
            Ok(value) => value,
            Err(error) => panic!("{}", error.quantity.into_str()),
        }
    }
}

impl TryFrom<f64> for Shadowing {
    type Error = RealError;

    fn try_from(db: f64) -> Result<Self, Self::Error> {
        Self::new(db)
    }
}

impl fmt::Display for Shadowing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} dB", self.0)
    }
}

/// A data rate, megabits per second (10⁶ bit/s): a flow's `rate_mbps`.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize)]
#[serde(try_from = "f64")]
pub struct Rate(f64);

impl Rate {
    /// `mbps` Mb/s, if it is a rate: the check of every constructor.
    const fn new(mbps: f64) -> Result<Self, RealError> {
        match Quantity::Rate.check(mbps) {
            Ok(mbps) => Ok(Self(mbps)),
            Err(error) => Err(error),
        }
    }

    /// The value, in its unit.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Rate {
    type Error = RealError;

    fn try_from(mbps: f64) -> Result<Self, Self::Error> {
        Self::new(mbps)
    }
}

impl fmt::Display for Rate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Mb/s", self.0)
    }
}

/// A share of a time in percent, 0 or more: a band's second of `channel.csv` (ADR-112, ADR-113).
/// Airtimes of overlapping frames add up, so a share has no upper bound.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Percent(f64);

impl Percent {
    /// `pct` %, if it is a share: the check of every constructor.
    const fn new(pct: f64) -> Result<Self, RealError> {
        match Quantity::Percent.check(pct) {
            Ok(pct) => Ok(Self(pct)),
            Err(error) => Err(error),
        }
    }

    /// `units` of `1 / one` %, as a fixed-point number of `one` units in one says it: finite and
    /// 0 or more whatever they are, so it needs no check. Exact while `units` is at most 2^53: the
    /// division rounds once.
    #[must_use]
    pub const fn of_units(units: u64, one: NonZeroU64) -> Self {
        Self(count_f64(units) / count_f64(one.get()))
    }

    /// The value, in its unit.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Percent {
    type Error = RealError;

    fn try_from(pct: f64) -> Result<Self, Self::Error> {
        Self::new(pct)
    }
}

impl fmt::Display for Percent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} %", self.0)
    }
}

/// A finite number in a metric's unit: a sample's value as a plot draws it, the infinite ones
/// apart (a reroute without recovery).
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Finite(f64);

impl Finite {
    /// `value`, if it is finite: the check of every constructor.
    const fn new(value: f64) -> Result<Self, RealError> {
        match Quantity::Finite.check(value) {
            Ok(value) => Ok(Self(value)),
            Err(error) => Err(error),
        }
    }

    /// The value.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Finite {
    type Error = RealError;

    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

/// A part of a whole, 0 to 1: the share of a plot's samples that are yes, or at most a value.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct Fraction(f64);

impl Fraction {
    /// `fraction`, if it is one: the check of every constructor.
    const fn new(fraction: f64) -> Result<Self, RealError> {
        match Quantity::Fraction.check(fraction) {
            Ok(fraction) => Ok(Self(fraction)),
            Err(error) => Err(error),
        }
    }

    /// `part` of `whole`, if it is no more than it: each counted exactly up to 2^53.
    #[must_use]
    pub(crate) fn of(part: usize, whole: NonZeroUsize) -> Option<Self> {
        let count = |n: usize| count_f64(u64::try_from(n).unwrap_or(u64::MAX));
        (part <= whole.get()).then(|| Self(count(part) / count(whole.get())))
    }

    /// The value.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Fraction {
    type Error = RealError;

    fn try_from(fraction: f64) -> Result<Self, Self::Error> {
        Self::new(fraction)
    }
}

/// `n`, a count of a run (samples, bytes, frames, µs), as a float: exact up to 2⁵³.
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "exact to 2^53; counts of a run stay below it"
)]
pub(crate) const fn count_f64(n: u64) -> f64 {
    n as f64
}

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
        seconds(s).map(Self).ok_or(SecondsError(s))
    }
}

impl From<Seconds> for Duration {
    fn from(Seconds(d): Seconds) -> Self {
        d
    }
}

impl fmt::Display for Seconds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} s", self.0.as_secs_f64())
    }
}

/// `s` seconds, the check of [`Seconds`] and the first of [`PositiveSeconds`]: a `Duration` if `s`
/// is finite, 0 or more and not too large for one. `Duration`'s error is dropped: it says only
/// which bound `s` misses, and the caller's error holds `s` itself.
fn seconds(s: f64) -> Option<Duration> {
    Duration::try_from_secs_f64(s).ok()
}

/// A closed interval: `low` to `high`, `low ≤ high`. TOML: `[low, high]`; a fixed value is
/// `[v, v]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(
    try_from = "[T; 2]",
    bound = "T: Deserialize<'de> + PartialOrd + fmt::Display"
)]
pub(crate) struct Interval<T> {
    low: T,
    high: T,
}

/// An interval whose low end is above its high end: its two ends, as given, shown in their unit
/// to the scenario's author.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("an interval [low, high] needs low ≤ high, got [{low}, {high}]")]
pub(crate) struct IntervalError<T> {
    low: T,
    high: T,
}

impl<T: PartialOrd> TryFrom<[T; 2]> for Interval<T> {
    type Error = IntervalError<T>;

    fn try_from([low, high]: [T; 2]) -> Result<Self, Self::Error> {
        if low <= high {
            Ok(Self { low, high })
        } else {
            Err(IntervalError { low, high })
        }
    }
}

impl<T: Copy> Interval<T> {
    /// The low end.
    #[must_use]
    pub(crate) const fn low(&self) -> T {
        self.low
    }

    /// The high end.
    #[must_use]
    pub(crate) const fn high(&self) -> T {
        self.high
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
    /// The time.
    #[must_use]
    pub const fn get(self) -> Duration {
        self.0
    }
}

impl TryFrom<f64> for PositiveSeconds {
    type Error = PositiveSecondsError;

    fn try_from(s: f64) -> Result<Self, Self::Error> {
        seconds(s)
            .and_then(|d| Self::try_from(d).ok())
            .ok_or(PositiveSecondsError(s))
    }
}

impl TryFrom<Duration> for PositiveSeconds {
    type Error = PositiveSecondsError;

    /// The time `d`, if it is not 0.
    fn try_from(d: Duration) -> Result<Self, Self::Error> {
        if d.is_zero() {
            Err(PositiveSecondsError(0.0))
        } else {
            Ok(Self(d))
        }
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
    /// The loss.
    #[must_use]
    pub(crate) const fn get(self) -> Db {
        self.0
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
mod testing;
#[cfg(test)]
mod tests;
