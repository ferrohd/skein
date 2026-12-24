// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The values of a scenario file, each valid by construction: deserializing one runs its check,
//! so the TOML parser reports a bad value at its position.

use std::fmt;
use std::num::{IntErrorKind, NonZeroU8, ParseIntError};
use std::str::FromStr;
use std::time::Duration;

use serde::Deserialize;
use skein_common::config::NodeId;
use skein_common::units::Db;
use thiserror::Error;

/// Longest scenario name: one path component of the report directory (08 §2.6), `NAME_MAX` on
/// Linux.
pub(super) const NAME_MAX_BYTES: usize = 255;
/// The shortest side of an area, metres (ADR-104): the link budget's reference distance (ADR-101),
/// within which moving changes no link.
const MIN_AREA_SIDE: f64 = 1.0;

/// The scenario's name: lowercase letters and digits in words joined by single hyphens, at most 255
/// bytes. It names the report directory `sim/reports/<name>/` (08 §2.6).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct ScenarioName(String);

/// A scenario name that is not a lowercase, hyphenated word list of at most 255 bytes.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a scenario name is lowercase letters and digits in words joined by single hyphens, \
     at most {NAME_MAX_BYTES} bytes: {0:?}"
)]
pub struct ScenarioNameError(String);

impl ScenarioName {
    /// The name.
    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ScenarioName {
    type Error = ScenarioNameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.len() <= NAME_MAX_BYTES && is_word_list(&name) {
            Ok(Self(name))
        } else {
            Err(ScenarioNameError(name))
        }
    }
}

/// Whether `name` is lowercase letters and digits in words joined by single hyphens: a name that
/// is safe in a path and reads the same everywhere.
pub(super) fn is_word_list(name: &str) -> bool {
    name.split('-').all(|w| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

impl fmt::Display for ScenarioName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The scenario's seed: every random choice of a run derives from it, so a run repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(transparent)]
pub struct Seed(u64);

impl Seed {
    /// The seed.
    #[must_use]
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for Seed {
    fn from(seed: u64) -> Self {
        Self(seed)
    }
}

impl fmt::Display for Seed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// The number of nodes of a run, 1 to the number of node IDs (254, 04 §9): each node has its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct NodeCount(NonZeroU8);

/// Text or a number that is not a node count.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NodeCountError {
    /// A whole number below 1 or above the number of node IDs, as written.
    #[error("a run has 1–{max} nodes, one per node ID, got {0}", max = node_ids())]
    OutOfRange(String),
    /// Not a whole number.
    #[error("{0:?} is not a whole number")]
    NotANumber(String, #[source] ParseIntError),
}

/// How many node IDs there are (04 §9).
fn node_ids() -> usize {
    NodeId::all().count()
}

impl NodeCount {
    /// The count.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0.get()
    }

    /// The count `n`, if a run can have that many nodes: as many as there are node IDs at most.
    const fn new(n: u8) -> Option<Self> {
        match (NodeId::new(n), NonZeroU8::new(n)) {
            (Some(_), Some(n)) => Some(Self(n)),
            (None, _) | (Some(_), None) => None,
        }
    }

    /// The count of `len` things, if it is a node count.
    pub(super) fn of_len(len: usize) -> Option<Self> {
        u8::try_from(len).ok().and_then(Self::new)
    }
}

impl TryFrom<i64> for NodeCount {
    type Error = NodeCountError;

    fn try_from(n: i64) -> Result<Self, Self::Error> {
        u8::try_from(n)
            .ok()
            .and_then(Self::new)
            .ok_or_else(|| NodeCountError::OutOfRange(n.to_string()))
    }
}

impl FromStr for NodeCount {
    type Err = NodeCountError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.parse::<i64>() {
            Ok(n) => Self::try_from(n),
            // Too many digits for i64: out of range all the same.
            Err(e)
                if matches!(
                    e.kind(),
                    IntErrorKind::PosOverflow | IntErrorKind::NegOverflow
                ) =>
            {
                Err(NodeCountError::OutOfRange(s.to_owned()))
            }
            Err(e) => Err(NodeCountError::NotANumber(s.to_owned(), e)),
        }
    }
}

impl fmt::Display for NodeCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A floating-point value outside the range its quantity allows.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error("{value} is not {rule}")]
pub struct RealError {
    value: f64,
    rule: &'static str,
}

/// A quantity held as a finite `f64` within a range, checked on construction.
macro_rules! real {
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
            pub(super) const fn constant($v: f64) -> Self {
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
    |v| true
);
real!(
    /// Antenna height above ground, metres.
    pub Height,
    "m",
    "a height of 0 m or more",
    |v| v >= 0.0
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
    |v| v > 0.0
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
    pub(crate) Rate,
    "Mb/s",
    "a rate above 0 Mb/s",
    |v| v > 0.0
);

impl Meters {
    /// The coordinate a `fraction` of the way from `self` to `to`.
    pub(crate) fn lerp(self, to: Self, fraction: f64) -> Self {
        Self(lerp(self.0, to.0, fraction))
    }
}

impl Height {
    /// The height a `fraction` of the way from `self` to `to`.
    pub(crate) fn lerp(self, to: Self, fraction: f64) -> Self {
        Self(lerp(self.0, to.0, fraction))
    }
}

impl Speed {
    /// The speed a `fraction` of the way from `self` to `to`.
    pub(crate) fn lerp(self, to: Self, fraction: f64) -> Self {
        Self(lerp(self.0, to.0, fraction))
    }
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

/// A point in the scenario's local frame (metres: x east, y north). TOML: `[x, y]`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(from = "[Meters; 2]")]
pub(crate) struct Point {
    /// East.
    pub(crate) x: Meters,
    /// North.
    pub(crate) y: Meters,
}

impl Point {
    /// The local frame's (0, 0).
    pub(super) const ORIGIN: Self = Self {
        x: Meters::constant(0.0),
        y: Meters::constant(0.0),
    };

    /// The point `east` steps of `spacing` east and `north` steps north of `self`; `None` beyond any
    /// finite coordinate. Rounding is monotonic, so when the farthest steps are finite, so is every
    /// nearer one.
    pub(super) fn stepped(self, east: u32, north: u32, spacing: Spacing) -> Option<Self> {
        let step = |c: Meters, n: u32| Meters::try_from(c.0 + f64::from(n) * spacing.get()).ok();
        Some(Self {
            x: step(self.x, east)?,
            y: step(self.y, north)?,
        })
    }
}

impl From<[Meters; 2]> for Point {
    fn from([x, y]: [Meters; 2]) -> Self {
        Self { x, y }
    }
}

impl fmt::Display for Point {
    /// To the centimetre, without trailing zeros: "(926.96, 453.68)", "(150, 0)".
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let metres = |v: f64| {
            let text = format!("{v:.2}");
            let text = text.trim_end_matches('0').trim_end_matches('.');
            // -0.001 rounds to "-0.00": the sign of nothing.
            if text == "-0" {
                "0".to_owned()
            } else {
                text.to_owned()
            }
        };
        write!(f, "({}, {})", metres(self.x.get()), metres(self.y.get()))
    }
}

/// A time in seconds: a finite number, 0 or more. TOML fields `*_s`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "f64")]
pub(super) struct Seconds(Duration);

/// A number of seconds that is negative, not finite, or too large for a `Duration`.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error("{0} is not a number of seconds, 0 or more")]
pub(super) struct SecondsError(f64);

impl Seconds {
    /// No time.
    pub(super) const ZERO: Self = Self(Duration::ZERO);
}

impl TryFrom<f64> for Seconds {
    type Error = SecondsError;

    fn try_from(s: f64) -> Result<Self, Self::Error> {
        #[expect(
            clippy::map_err_ignore,
            reason = "the error holds the value; Duration's says only which bound it misses"
        )]
        let duration = Duration::try_from_secs_f64(s).map_err(|_| SecondsError(s))?;
        Ok(Self(duration))
    }
}

impl From<Seconds> for Duration {
    fn from(Seconds(d): Seconds) -> Self {
        d
    }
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
    /// The low end.
    #[must_use]
    pub const fn low(&self) -> T {
        self.low
    }

    /// The high end.
    #[must_use]
    pub const fn high(&self) -> T {
        self.high
    }

    /// The same interval with each end converted.
    pub(super) fn map<U>(self, f: impl Fn(T) -> U) -> Interval<U> {
        Interval {
            low: f(self.low),
            high: f(self.high),
        }
    }
}

/// A rectangle of the local frame, sides along its axes, each at least 1 m (ADR-104). TOML:
/// `{ min = [x, y], max = [x, y] }`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "RawArea")]
pub struct Area {
    min: Point,
    max: Point,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawArea {
    min: Point,
    max: Point,
}

/// An area with a side shorter than 1 m, or its corners swapped.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error(
    "an area's max is at least {MIN_AREA_SIDE} m east and north of its min, got {min} to {max}"
)]
pub(crate) struct AreaError {
    min: Point,
    max: Point,
}

impl TryFrom<RawArea> for Area {
    type Error = AreaError;

    fn try_from(RawArea { min, max }: RawArea) -> Result<Self, Self::Error> {
        Self::new(min, max)
    }
}

impl Area {
    /// The area from `min` to `max`.
    ///
    /// # Errors
    /// [`AreaError`] when `max` is less than 1 m east or north of `min`.
    pub(crate) fn new(min: Point, max: Point) -> Result<Self, AreaError> {
        let side = |a: Meters, b: Meters| b.get() - a.get() >= MIN_AREA_SIDE;
        if side(min.x, max.x) && side(min.y, max.y) {
            Ok(Self { min, max })
        } else {
            Err(AreaError { min, max })
        }
    }

    /// The point a fraction `east` of the way across and `north` of the way up.
    pub(crate) fn at(&self, east: f64, north: f64) -> Point {
        Point {
            x: self.min.x.lerp(self.max.x, east),
            y: self.min.y.lerp(self.max.y, north),
        }
    }

    /// Whether `point` is in it, edges included.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn contains(&self, point: Point) -> bool {
        (self.min.x.get()..=self.max.x.get()).contains(&point.x.get())
            && (self.min.y.get()..=self.max.y.get()).contains(&point.y.get())
    }
}

impl fmt::Display for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}–{}", self.min, self.max)
    }
}

/// A time above 0. TOML fields `*_s` that cannot be 0, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "f64")]
pub(crate) struct PositiveSeconds(Duration);

/// A number of seconds that is not above 0, or too large for a `Duration`.
#[derive(Debug, Clone, Copy, PartialEq, Error)]
#[error("{0} is not a number of seconds above 0")]
pub(crate) struct PositiveSecondsError(f64);

impl PositiveSeconds {
    /// The time.
    #[must_use]
    pub(crate) const fn get(self) -> Duration {
        self.0
    }
}

impl TryFrom<f64> for PositiveSeconds {
    type Error = PositiveSecondsError;

    fn try_from(s: f64) -> Result<Self, Self::Error> {
        Duration::try_from_secs_f64(s)
            .ok()
            .filter(|d| !d.is_zero())
            .map(Self)
            .ok_or(PositiveSecondsError(s))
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
mod tests {
    use super::*;

    #[test]
    fn scenario_names_are_hyphenated_lowercase_words() {
        for (name, valid) in [
            ("gateway-failover", true),
            ("chain", true),
            ("dense-50", true),
            ("x", true),
            ("", false),
            ("Chain", false),
            ("chain-", false),
            ("-chain", false),
            ("chain--k", false),
            ("chain k", false),
            ("chain_k", false),
            ("chaîne", false),
            ("../x", false),
        ] {
            assert_eq!(
                ScenarioName::try_from(name.to_owned()).is_ok(),
                valid,
                "{name:?}"
            );
        }
        let longest = "a".repeat(NAME_MAX_BYTES);
        assert!(ScenarioName::try_from(longest.clone()).is_ok());
        assert!(ScenarioName::try_from(longest + "a").is_err());
    }

    #[test]
    fn a_count_that_is_not_a_number_says_so() {
        for (text, message) in [
            ("twenty", "\"twenty\" is not a whole number"),
            ("1.5", "\"1.5\" is not a whole number"),
            ("", "\"\" is not a whole number"),
            ("0", "a run has 1–254 nodes, one per node ID, got 0"),
            ("-1", "a run has 1–254 nodes, one per node ID, got -1"),
            (
                "99999999999999999999",
                "a run has 1–254 nodes, one per node ID, got 99999999999999999999",
            ),
        ] {
            let error = text.parse::<NodeCount>().expect_err(text);
            assert_eq!(error.to_string(), message, "{text:?}");
        }
    }

    #[test]
    fn quantities_without_a_unit_print_the_number_alone() {
        assert_eq!(PathLossExponent::constant(3.3).to_string(), "3.3");
        assert_eq!(Shadowing::constant(6.0).to_string(), "6 dB");
    }

    #[test]
    fn a_step_beyond_any_finite_coordinate_is_none() {
        let spacing = Spacing::constant(150.0);
        assert_eq!(
            Point::ORIGIN.stepped(2, 1, spacing),
            Some(Point::from([
                Meters::constant(300.0),
                Meters::constant(150.0)
            ]))
        );
        let far = Point::from([Meters::constant(1e308), Meters::constant(0.0)]);
        assert_eq!(
            far.stepped(0, 100, Spacing::constant(1e306)).map(|p| p.x),
            Some(far.x)
        );
        assert_eq!(far.stepped(1, 0, Spacing::constant(1e308)), None);
    }

    #[test]
    fn a_node_count_is_one_to_the_number_of_node_ids() {
        for (n, valid) in [
            (1, true),
            (50, true),
            (254, true),
            (0, false),
            (255, false),
            (-1, false),
        ] {
            assert_eq!(NodeCount::try_from(n).is_ok(), valid, "{n}");
        }
        assert_eq!("20".parse::<NodeCount>().map(NodeCount::get), Ok(20));
        assert!("twenty".parse::<NodeCount>().is_err());
        assert!("99999999999999999999".parse::<NodeCount>().is_err());
    }

    #[test]
    fn quantities_reject_non_finite_values_and_values_out_of_range() {
        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(Meters::try_from(v).is_err(), "{v}");
        }
        assert!(Meters::try_from(-12.5).is_ok());
        assert!(Height::try_from(0.0).is_ok());
        assert!(Height::try_from(-0.1).is_err());
        assert!(Spacing::try_from(0.0).is_err());
        assert!(Speed::try_from(0.0).is_err());
        assert!(PathLossExponent::try_from(0.0).is_err());
        assert!(Shadowing::try_from(0.0).is_ok());
        assert!(Shadowing::try_from(-1.0).is_err());
        assert!(Distance::try_from(0.0).is_ok());
        assert!(Distance::try_from(-0.1).is_err());
        for (lat, valid) in [(-90.0, true), (90.0, true), (41.9, true), (90.1, false)] {
            assert_eq!(Latitude::try_from(lat).is_ok(), valid, "{lat}");
        }
        for (lon, valid) in [(-180.0, true), (180.0, true), (12.5, true), (-180.1, false)] {
            assert_eq!(Longitude::try_from(lon).is_ok(), valid, "{lon}");
        }
    }

    #[test]
    fn points_show_to_the_centimetre_without_trailing_zeros() {
        for ((x, y), shown) in [
            ((0.0, 0.0), "(0, 0)"),
            ((150.0, -300.0), "(150, -300)"),
            ((926.961_962, 453.678_629), "(926.96, 453.68)"),
            ((262.471_733, 422.095_313), "(262.47, 422.1)"),
            ((-0.001, 12.5), "(0, 12.5)"),
        ] {
            let point = Point {
                x: Meters::try_from(x).expect("metres"),
                y: Meters::try_from(y).expect("metres"),
            };
            assert_eq!(point.to_string(), shown);
        }
    }

    #[test]
    fn a_value_between_two_ends_stays_between_them() {
        let m = |v: f64| Meters::try_from(v).expect("finite");
        for (a, b, f, expected) in [
            (0.0, 10.0, 0.25, 2.5),
            (10.0, 0.0, 0.25, 7.5),
            (-5.0, 5.0, 0.5, 0.0),
            (1.0, 2.0, -1.0, 1.0),
            (1.0, 2.0, 2.0, 2.0),
            (1.0, 2.0, f64::NAN, 1.0),
            (-f64::MAX, f64::MAX, 1.0, f64::MAX),
        ] {
            assert_eq!(m(a).lerp(m(b), f).get(), expected, "{a} to {b} at {f}");
        }
        let h = |v: f64| Height::try_from(v).expect("not negative");
        assert_eq!(h(0.0).lerp(h(120.0), 0.5).get(), 60.0);
    }

    #[test]
    fn seconds_are_finite_and_not_negative_and_positive_seconds_not_zero() {
        assert_eq!(
            Seconds::try_from(0.0).map(Duration::from),
            Ok(Duration::ZERO)
        );
        assert_eq!(
            Seconds::try_from(2.5).map(Duration::from),
            Ok(Duration::from_millis(2500))
        );
        for s in [-1.0, f64::NAN, f64::INFINITY, 1e300] {
            assert!(Seconds::try_from(s).is_err(), "{s}");
        }
        assert!(PositiveSeconds::try_from(0.0).is_err());
        assert!(PositiveSeconds::try_from(600.0).is_ok());
    }

    #[test]
    fn an_attenuation_is_above_0_db_to_the_hundredth() {
        for (db, shown) in [
            (10.0, Some("10 dB")),
            (0.01, Some("0.01 dB")),
            (2.5, Some("2.5 dB")),
            (3.456, Some("3.45 dB")),
            (0.009, None),
            (0.0, None),
            (-3.0, None),
            (f64::NAN, None),
            (f64::INFINITY, None),
        ] {
            assert_eq!(
                Attenuation::try_from(db)
                    .ok()
                    .map(|a| a.to_string())
                    .as_deref(),
                shown,
                "{db}"
            );
        }
    }
}
