// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Physical units. Each unit is its own type so that values cannot be mixed up (AGENTS.md).
//!
//! Decibel values ([`Dbm`], [`Dbi`], [`Db`]) are whole hundredths of a decibel, the resolution of
//! the kernel's mBm and mBi (nl80211, regulatory database), so the TX power formula (05 §2.3) is
//! exact (ADR-080). They carry only the arithmetic the formula needs, saturating at the range of
//! `i32`.

use std::fmt;
use std::hash::Hash;
use std::marker::PhantomData;
use std::num::NonZeroU64;
use std::ops::{Add, Sub};
use std::time::Duration;

use serde::Deserialize;
use thiserror::Error;

/// Hundredths per decibel.
const HUNDREDTHS: i32 = 100;
/// [`HUNDREDTHS`] as a float, for converting parsed values.
const HUNDREDTHS_F64: f64 = 100.0;

/// A value that is not a finite number (NaN or infinite).
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error("{0} is not a finite number")]
pub struct NonFiniteError(pub f64);

mod sealed {
    /// Which way a value finer than 0.01 dB is rounded: towards the lower TX power (ADR-080), by the
    /// unit type (ADR-116), so other uses of a unit (an RSSI, an SNR, an impairment) round the same
    /// way.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Rounding {
        /// Towards −∞.
        Down,
        /// Towards +∞.
        Up,
    }

    pub trait Sealed {
        const SYMBOL: &'static str;
        const ROUNDING: Rounding;
    }
}

use sealed::Rounding;

/// The unit of a [`Decibels`] value; implemented by [`Milliwatt`], [`Isotropic`] and [`Ratio`] only.
pub trait Unit: sealed::Sealed + Copy + Eq + Ord + Hash {}

/// Power relative to 1 mW: dBm. Finer values round down: every dBm value in the TX power formula
/// is a limit, a request or a card maximum, where less is the safe side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Milliwatt {}

/// Antenna gain relative to an isotropic radiator: dBi. Finer values round up: more gain means
/// less TX power.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Isotropic {}

/// A plain ratio such as a feed-line loss: dB. Finer values round down: less loss means less TX
/// power.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ratio {}

impl sealed::Sealed for Milliwatt {
    const SYMBOL: &'static str = "dBm";
    const ROUNDING: Rounding = Rounding::Down;
}
impl sealed::Sealed for Isotropic {
    const SYMBOL: &'static str = "dBi";
    const ROUNDING: Rounding = Rounding::Up;
}
impl sealed::Sealed for Ratio {
    const SYMBOL: &'static str = "dB";
    const ROUNDING: Rounding = Rounding::Down;
}
impl Unit for Milliwatt {}
impl Unit for Isotropic {}
impl Unit for Ratio {}

/// A decibel value in whole hundredths of a decibel. The ordering is the numeric one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "f64", bound = "U: Unit")]
pub struct Decibels<U: Unit>(i32, PhantomData<U>);

/// A power level in dBm.
///
/// Two powers do not add: a sum of decibels is a product of linear values, and milliwatts times
/// milliwatts is no power, so `Dbm + Dbm` does not compile:
///
/// ```compile_fail,E0277
/// use skein_common::units::Dbm;
/// let sum = Dbm::from_whole(10) + Dbm::from_whole(10);
/// ```
pub type Dbm = Decibels<Milliwatt>;
/// An antenna gain in dBi; may be negative (A6 is a regulatory check, not a type rule: the TX
/// power formula's antenna data passes it).
///
/// Two gains do not add: each gain adds to a power ([`Dbm`] + [`Dbi`]), so `Dbi + Dbi` does not
/// compile:
///
/// ```compile_fail,E0369
/// use skein_common::units::Dbi;
/// let sum = Dbi::from_whole(5) + Dbi::from_whole(5);
/// ```
pub type Dbi = Decibels<Isotropic>;
/// A ratio in dB, e.g. a feed-line loss; may be negative (A6 is a regulatory check).
pub type Db = Decibels<Ratio>;

impl<U: Unit> Decibels<U> {
    /// Zero.
    pub const ZERO: Self = Self::from_hundredths(0);

    /// A whole number of decibels (for constants from the plan).
    #[must_use]
    #[expect(
        clippy::as_conversions,
        reason = "i16 to i32 widens; From is not callable in a const fn"
    )]
    pub const fn from_whole(decibels: i16) -> Self {
        // Never saturates: |i16| × 100 fits in i32.
        Self::from_hundredths((decibels as i32).saturating_mul(HUNDREDTHS))
    }

    /// A value in hundredths of a decibel (mBm, mBi, mB).
    #[must_use]
    pub const fn from_hundredths(hundredths: i32) -> Self {
        Self(hundredths, PhantomData)
    }

    /// The value in hundredths of a decibel (mBm, mBi, mB).
    #[must_use]
    pub const fn hundredths(self) -> i32 {
        self.0
    }
}

impl<U: Unit> TryFrom<f64> for Decibels<U> {
    type Error = NonFiniteError;

    /// A value with at most two decimals as written (e.g. `4.9`, `2.15`) is taken exactly; a finer
    /// one is rounded to the safe side of the unit (ADR-080); very large values saturate.
    fn try_from(value: f64) -> Result<Self, Self::Error> {
        if value.is_finite() {
            Ok(Self::from_hundredths(to_hundredths(value, U::ROUNDING)))
        } else {
            Err(NonFiniteError(value))
        }
    }
}

impl<U: Unit> fmt::Display for Decibels<U> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.0 < 0 { "-" } else { "" };
        let magnitude = self.0.unsigned_abs();
        let (whole, fraction) = (magnitude / 100, magnitude % 100);
        match (fraction, fraction % 10) {
            (0, _) => write!(f, "{sign}{whole} {}", U::SYMBOL),
            (_, 0) => write!(f, "{sign}{whole}.{} {}", fraction / 10, U::SYMBOL),
            _ => write!(f, "{sign}{whole}.{fraction:02} {}", U::SYMBOL),
        }
    }
}

impl<U: Unit> fmt::Debug for Decibels<U> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// EIRP limit − antenna gain: the power at the antenna port that meets the limit (05 §2.3).
impl Sub<Dbi> for Dbm {
    type Output = Self;

    fn sub(self, gain: Dbi) -> Self {
        Self::from_hundredths(self.0.saturating_sub(gain.0))
    }
}

/// Power at the antenna port + antenna gain: the EIRP (05 §2.3).
impl Add<Dbi> for Dbm {
    type Output = Self;

    fn add(self, gain: Dbi) -> Self {
        Self::from_hundredths(self.0.saturating_add(gain.0))
    }
}

/// Power at the antenna port + feed loss: the card power that delivers it (05 §2.3).
impl Add<Db> for Dbm {
    type Output = Self;

    fn add(self, loss: Db) -> Self {
        Self::from_hundredths(self.0.saturating_add(loss.0))
    }
}

/// Card power − feed loss: the power at the antenna port (05 §2.3).
impl Sub<Db> for Dbm {
    type Output = Self;

    fn sub(self, loss: Db) -> Self {
        Self::from_hundredths(self.0.saturating_sub(loss.0))
    }
}

/// An antenna's gain less the loss of its cable: the gain seen from the card's port, e.g. a
/// receiver's in a link budget.
impl Sub<Db> for Dbi {
    type Output = Self;

    fn sub(self, loss: Db) -> Self {
        Self::from_hundredths(self.0.saturating_sub(loss.0))
    }
}

/// The ratio of two powers in dB, e.g. a received power over the noise level: an SNR.
impl Sub for Dbm {
    type Output = Db;

    fn sub(self, other: Self) -> Db {
        Db::from_hundredths(self.0.saturating_sub(other.0))
    }
}

/// Whole hundredths in the finite `value`.
fn to_hundredths(value: f64, rounding: Rounding) -> i32 {
    // A decimal with at most two places (TOML, JSON) parses to the binary number nearest to it,
    // and the nearest whole number of hundredths divided by 100 gives exactly that number back.
    let nearest = (value * HUNDREDTHS_F64).round();
    #[expect(
        clippy::float_cmp,
        reason = "exact equality is the test: both sides are correctly rounded"
    )]
    let exact = nearest / HUNDREDTHS_F64 == value;
    if exact {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::as_conversions,
            reason = "float-to-integer `as` saturates, which is the intended overflow behaviour"
        )]
        return nearest as i32;
    }
    directed_hundredths(value, rounding)
}

/// Hundredths in the exact binary value of the finite `value`, rounded in `rounding`'s direction,
/// computed on its integer mantissa and exponent so no floating-point rounding is involved.
#[expect(
    clippy::arithmetic_side_effects,
    reason = "bounded by binary64's fields: an 11-bit exponent, a 53-bit mantissa × 100 in u128, \
              a magnitude at most i64::MAX"
)]
fn directed_hundredths(value: f64, rounding: Rounding) -> i32 {
    const FRACTION_BITS: u32 = 52;
    const EXPONENT_MASK: u64 = 0x7ff;
    const EXPONENT_BIAS: i32 = 1075;
    let bits = value.to_bits();
    let negative = value.is_sign_negative();
    let fraction = bits & ((1 << FRACTION_BITS) - 1);
    #[expect(clippy::expect_used, reason = "an invariant: the mask keeps 11 bits")]
    let biased = i32::try_from((bits >> FRACTION_BITS) & EXPONENT_MASK)
        .expect("an 11-bit exponent fits in i32");
    // |value| = mantissa × 2^exponent (IEEE 754 binary64).
    let (mantissa, exponent) = match biased {
        0 => (fraction, 1 - EXPONENT_BIAS),
        _ => (fraction | 1 << FRACTION_BITS, biased - EXPONENT_BIAS),
    };
    let scaled = u128::from(mantissa) * 100;
    // A whole binary value has a whole number of hundredths; only a huge one gets here (any value
    // up to 2^46 with no fraction is exact above), so it saturates.
    let Ok(shift) = u32::try_from(-exponent) else {
        return if negative { i32::MIN } else { i32::MAX };
    };
    let (whole, inexact) = match scaled.checked_shr(shift) {
        Some(whole) => (whole, whole << shift != scaled),
        None => (0, scaled != 0),
    };
    let away_from_zero = inexact
        && match (rounding, negative) {
            (Rounding::Up, false) | (Rounding::Down, true) => true,
            (Rounding::Up, true) | (Rounding::Down, false) => false,
        };
    let magnitude = i64::try_from(whole + u128::from(away_from_zero)).unwrap_or(i64::MAX);
    let signed = if negative { -magnitude } else { magnitude };
    i32::try_from(signed).unwrap_or(if negative { i32::MIN } else { i32::MAX })
}

/// A distance in whole metres, at least 1: a band's link distance as the profile gives it (05 §2.1
/// `distanceM`, Nix `types.ints.positive`), which sets the card's coverage class (04 §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(transparent)]
pub struct Metres(NonZeroU64);

impl Metres {
    /// `metres` metres.
    #[must_use]
    pub const fn new(metres: NonZeroU64) -> Self {
        Self(metres)
    }

    /// The distance in metres.
    #[must_use]
    pub const fn get(self) -> NonZeroU64 {
        self.0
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
    pub const fn as_duration(self) -> Duration {
        Duration::from_micros(self.0.get().saturating_mul(1024))
    }
}

#[cfg(test)]
mod tests;
