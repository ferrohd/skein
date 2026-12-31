// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The values of a scenario file that only the scenario has, each valid by construction:
//! deserializing one runs its check, so the TOML parser reports a bad value at its position. The
//! values it shares with the model are in [`crate::units`], [`crate::geo`] and [`crate::ids`].
//! The first layer of the scenario: nothing here uses the rest of it.

use std::collections::BTreeSet;
use std::fmt;
use std::marker::PhantomData;
use std::num::{IntErrorKind, NonZeroU8, NonZeroU16, NonZeroU32, ParseIntError};
use std::ops::RangeInclusive;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use serde::de::{self, Unexpected, Visitor};
use serde::{Deserialize, Serialize};
use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// `NAME_MAX` (`include/uapi/linux/limits.h`): the longest scenario name, one path component of the
/// report directory (08 §2.6); a flow's and an assert's file names are as long at most.
pub(crate) const NAME_MAX_BYTES: usize = 255;

/// Whether `name` is lowercase letters and digits in words joined by single hyphens: a name that
/// is safe in a path and reads the same everywhere. The rule of the scenario's names, its flows'
/// and its asserts'.
#[must_use]
pub(crate) fn is_word_list(name: &str) -> bool {
    name.split('-').all(|w| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

/// The scenario's name: lowercase letters and digits in words joined by single hyphens, at most
/// 255 bytes. It names the report directory `sim/reports/<name>/` (08 §2.6). It is written as the
/// name.
///
/// The field is private, so code outside this module cannot build one unchecked:
///
/// ```compile_fail,E0423
/// use skein_sim_model::scenario::ScenarioName;
///
/// let name = ScenarioName("../Reports".to_owned());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct ScenarioName(String);

impl ScenarioName {
    /// The name.
    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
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

impl fmt::Display for ScenarioName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A scenario name that is not a lowercase, hyphenated word list of at most 255 bytes.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a scenario name is lowercase letters and digits in words joined by single hyphens, at most \
     {NAME_MAX_BYTES} bytes: {0:?}"
)]
pub struct ScenarioNameError(String);

/// The number of nodes of a run, 1 to the number of node IDs (254, 04 §9): each node has its own.
/// Node IDs start at 1, so the counts are the node IDs' range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct NodeCount(NonZeroU8);

impl NodeCount {
    /// The counts: [`NodeId::RANGE`], one node per node ID.
    pub(crate) const RANGE: RangeInclusive<u8> = NodeId::RANGE;

    /// The value `n`, if it is in range.
    #[must_use]
    pub(crate) const fn new(n: u8) -> Option<Self> {
        match NonZeroU8::new(n) {
            Some(count) if n >= *Self::RANGE.start() && n <= *Self::RANGE.end() => {
                Some(Self(count))
            }
            _ => None,
        }
    }

    /// The count.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0.get()
    }

    /// The count of `len` things, if it is a node count.
    pub(super) fn of_len(len: usize) -> Option<Self> {
        u8::try_from(len).ok().and_then(Self::new)
    }
}

impl TryFrom<i64> for NodeCount {
    type Error = NodeCountError;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        u8::try_from(value)
            .ok()
            .filter(|n| Self::RANGE.contains(n))
            .and_then(NonZeroU8::new)
            .map(Self)
            .ok_or_else(|| NodeCountError::OutOfRange(value.to_string()))
    }
}

impl fmt::Display for NodeCount {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Text or a number that is not a node count.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NodeCountError {
    /// A whole number below 1 or above the number of node IDs, as written.
    #[error(
        "a run has {min}–{max} nodes, one per node ID, got {0}",
        min = NodeCount::RANGE.start(),
        max = NodeCount::RANGE.end()
    )]
    OutOfRange(String),
    /// Not a whole number.
    #[error("{0:?} is not a whole number")]
    NotANumber(String, #[source] ParseIntError),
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

/// A traffic kind. The text form is its name in a scenario file (`kind = "…"`).
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TrafficKind {
    /// [`Traffic::Ptt`](super::Traffic::Ptt).
    #[strum(to_string = "ptt")]
    Ptt,
    /// [`Traffic::Cot`](super::Traffic::Cot).
    #[strum(to_string = "cot")]
    Cot,
    /// [`Traffic::Geochat`](super::Traffic::Geochat).
    #[strum(to_string = "geochat")]
    Geochat,
    /// [`Traffic::VideoSource`](super::Traffic::VideoSource).
    #[strum(to_string = "video_source")]
    VideoSource,
    /// [`Traffic::VideoSubscribe`](super::Traffic::VideoSubscribe).
    #[strum(to_string = "video_subscribe")]
    VideoSubscribe,
    /// [`Traffic::Bulk`](super::Traffic::Bulk).
    #[strum(to_string = "bulk")]
    Bulk,
    /// [`Traffic::Internet`](super::Traffic::Internet).
    #[strum(to_string = "internet")]
    Internet,
    /// [`Traffic::TcpTls`](super::Traffic::TcpTls).
    #[strum(to_string = "tcp_tls")]
    TcpTls,
    /// [`Traffic::Probe`](super::Traffic::Probe).
    #[strum(to_string = "probe")]
    Probe,
    /// [`Traffic::Broadcast`](super::Traffic::Broadcast).
    #[strum(to_string = "broadcast")]
    Broadcast,
}

impl TextForm for TrafficKind {
    const WHAT: &'static str = "traffic kind";
}

/// A probe packet's UDP payload, 64 bytes (ADR-110): small, so the probe barely loads the path it
/// measures.
pub const PROBE_SIZE: DatagramSize = match DatagramSize::new(64) {
    Some(size) => size,
    None => panic!("a probe's payload is a datagram size"),
};

/// The generators' header at the start of every datagram (ADR-110): the smallest datagram.
pub const DATAGRAM_HEADER_BYTES: u16 = 24;
/// The largest datagram: a packet of `bat0`'s MTU ([`BAT0_MTU`](skein_common::mtu::BAT0_MTU),
/// 04 §4.3) less the IPv4 (20 B) and UDP (8 B) headers, so no datagram is fragmented. skein-sim
/// checks it against the headers' cited sizes.
pub const DATAGRAM_MAX_BYTES: u16 = 1472;

/// A UDP datagram's payload, [`DATAGRAM_HEADER_BYTES`] to [`DATAGRAM_MAX_BYTES`] bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct DatagramSize(NonZeroU16);

impl DatagramSize {
    /// The sizes, [`DATAGRAM_HEADER_BYTES`] to [`DATAGRAM_MAX_BYTES`] bytes.
    pub(crate) const RANGE: RangeInclusive<u16> = DATAGRAM_HEADER_BYTES..=DATAGRAM_MAX_BYTES;

    /// The value `n`, if it is in range.
    #[must_use]
    pub(crate) const fn new(n: u16) -> Option<Self> {
        match NonZeroU16::new(n) {
            Some(size) if n >= *Self::RANGE.start() && n <= *Self::RANGE.end() => Some(Self(size)),
            _ => None,
        }
    }

    /// The payload's bytes.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0.get()
    }
}

impl TryFrom<i64> for DatagramSize {
    type Error = DatagramSizeError;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        u16::try_from(value)
            .ok()
            .filter(|n| Self::RANGE.contains(n))
            .and_then(NonZeroU16::new)
            .map(Self)
            .ok_or(DatagramSizeError(value))
    }
}

impl fmt::Display for DatagramSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} B", self.0)
    }
}

/// A datagram size outside [`DATAGRAM_HEADER_BYTES`]–[`DATAGRAM_MAX_BYTES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error(
    "a datagram is {min}–{max} bytes (one 1500-byte frame), got {0}",
    min = DatagramSize::RANGE.start(),
    max = DatagramSize::RANGE.end()
)]
pub struct DatagramSizeError(i64);

/// The largest TLS response, bytes: 2³² − 1 (ADR-126 item 1).
const RESPONSE_MAX_BYTES: u32 = u32::MAX;

/// A TLS session's response (ADR-126): what the server sends after the request, 1 byte or more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct ResponseSize(NonZeroU32);

impl ResponseSize {
    /// The sizes, 1 B up to 2³² − 1 (ADR-126 item 1).
    pub(crate) const RANGE: RangeInclusive<u32> = 1..=RESPONSE_MAX_BYTES;

    /// The value `n`, if it is in range.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn new(n: u32) -> Option<Self> {
        match NonZeroU32::new(n) {
            Some(size) if n >= *Self::RANGE.start() && n <= *Self::RANGE.end() => Some(Self(size)),
            _ => None,
        }
    }

    /// The response's bytes.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

impl TryFrom<i64> for ResponseSize {
    type Error = ResponseSizeError;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        u32::try_from(value)
            .ok()
            .filter(|n| Self::RANGE.contains(n))
            .and_then(NonZeroU32::new)
            .map(Self)
            .ok_or(ResponseSizeError(value))
    }
}

impl fmt::Display for ResponseSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} B", self.0)
    }
}

/// A response size below 1 byte, or beyond a `u32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error(
    "a response is {min} to {max} bytes, got {0}",
    min = ResponseSize::RANGE.start(),
    max = ResponseSize::RANGE.end()
)]
pub struct ResponseSizeError(i64);

/// What a flow's file name adds to its name: its rows are CSV (ADR-110).
const FLOW_FILE_SUFFIX: &str = ".csv";

/// The longest flow name, whose file name ([`FlowName::file_name`]) is one path component.
const FLOW_NAME_MAX_BYTES: usize = NAME_MAX_BYTES - FLOW_FILE_SUFFIX.len();

/// A flow's name: lowercase letters and digits in words joined by single hyphens, as a scenario's,
/// at most 251 bytes (`NAME_MAX` less `.csv`). It names the flow's CSV file (ADR-110).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct FlowName(String);

impl TryFrom<String> for FlowName {
    type Error = FlowNameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.len() <= FLOW_NAME_MAX_BYTES && is_word_list(&name) {
            Ok(Self(name))
        } else {
            Err(FlowNameError(name))
        }
    }
}

impl fmt::Display for FlowName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A flow name that is not a lowercase, hyphenated word list, or too long.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a flow name is lowercase letters and digits in words joined by single hyphens, at most \
     {FLOW_NAME_MAX_BYTES} bytes: {0:?}"
)]
pub struct FlowNameError(String);

impl FlowName {
    /// The name.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// The name of the flow's file in the run's `flows/`: `<name>.csv` (ADR-110), at most
    /// `NAME_MAX` bytes.
    #[must_use]
    pub fn file_name(&self) -> String {
        format!("{}{FLOW_FILE_SUFFIX}", self.0)
    }

    /// The name of a flow without one: its kind with hyphens for underscores, and its position
    /// among the scenario's flows, from 1 (`probe-1`, `tcp-tls-4`).
    pub(super) fn default_for(kind: TrafficKind, position: usize) -> Self {
        Self(default_name(kind.into(), position))
    }
}

/// The name of a flow or an assert without one: `kind`, its traffic kind or its metric, with
/// hyphens for underscores, a hyphen and `position`.
pub(crate) fn default_name(kind: &'static str, position: usize) -> String {
    format!("{}-{position}", kind.replace('_', "-"))
}

/// The names of a scenario's flows, or of its asserts, as their checks go through them: each one's
/// given or its default, and no two the same.
#[derive(Debug)]
pub(crate) struct Names<T>(BTreeSet<T>);

impl<T: Clone + Ord> Names<T> {
    /// None yet.
    pub(crate) const fn new() -> Self {
        Self(BTreeSet::new())
    }

    /// The next one's name: `given`, or `default` without one.
    ///
    /// # Errors
    /// The name, when an earlier one has it.
    pub(crate) fn name(&mut self, given: Option<T>, default: impl FnOnce() -> T) -> Result<T, T> {
        let name = given.unwrap_or_else(default);
        if self.0.insert(name.clone()) {
            Ok(name)
        } else {
            Err(name)
        }
    }
}

/// A value a scenario writes as an integer, or as one keyword instead: a group's `count`
/// (`"rest"`), a session's `to` (`"internet"`). [`IntOr`] reads it.
pub(super) trait IntOrKeyword: Sized {
    /// The keyword.
    const KEYWORD: &'static str;
    /// The value the keyword stands for.
    const OF_KEYWORD: Self;

    /// The value integer `n` stands for, if it is one the value takes.
    fn of_integer(n: i64) -> Option<Self>;

    /// The integers the value takes, as its errors name them: `a node ID`.
    fn integers(f: &mut fmt::Formatter<'_>) -> fmt::Result;
}

/// The serde visitor of a `T`, an [`IntOrKeyword`]: its own, where `#[serde(untagged)]` would read
/// it too, so that an error names the integers and the keyword it takes.
#[derive(Debug)]
pub(super) struct IntOr<T>(PhantomData<T>);

impl<T> IntOr<T> {
    /// The visitor.
    pub(super) const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T: IntOrKeyword> Visitor<'_> for IntOr<T> {
    type Value = T;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        T::integers(f)?;
        write!(f, ", or \"{}\"", T::KEYWORD)
    }

    fn visit_i64<E: de::Error>(self, n: i64) -> Result<T, E> {
        T::of_integer(n).ok_or_else(|| E::invalid_value(Unexpected::Signed(n), &self))
    }

    fn visit_str<E: de::Error>(self, s: &str) -> Result<T, E> {
        if s == T::KEYWORD {
            Ok(T::OF_KEYWORD)
        } else {
            Err(E::invalid_value(Unexpected::Str(s), &self))
        }
    }
}

/// A route file's path within the scenario's directory, which it is resolved against (08 §2.4,
/// ADR-103): one or more names, neither absolute nor with `..`, so that a directory joined with it
/// holds it. A run's directory keeps the file there (08 §2.6). Without the `.` components it was
/// written with: `./routes/convoy.geojson` is `routes/convoy.geojson`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct RouteFile(PathBuf);

/// A route file's path that is absolute, has `..`, or names no file.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a route file is a path within the scenario's directory: relative, without `..`, got {0:?}"
)]
pub struct RouteFileError(String);

impl RouteFile {
    /// The path, relative.
    #[must_use]
    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for RouteFile {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl TryFrom<String> for RouteFile {
    type Error = RouteFileError;

    fn try_from(file: String) -> Result<Self, Self::Error> {
        let mut path = PathBuf::new();
        for component in Path::new(&file).components() {
            match component {
                Component::Normal(name) => path.push(name),
                Component::CurDir => {}
                Component::Prefix(_) | Component::RootDir | Component::ParentDir => {
                    return Err(RouteFileError(file));
                }
            }
        }
        if path.as_os_str().is_empty() {
            return Err(RouteFileError(file));
        }
        Ok(Self(path))
    }
}

/// The transport of a bulk flow. The text form is its name in a scenario file
/// (`protocol = "…"`).
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub(crate) enum Transport {
    /// TCP.
    #[strum(to_string = "tcp")]
    Tcp,
    /// UDP.
    #[strum(to_string = "udp")]
    Udp,
}

impl TextForm for Transport {
    const WHAT: &'static str = "protocol";
}

impl TryFrom<String> for Transport {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// A PTT talkgroup, 1–16 (04 §9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct Talkgroup(NonZeroU8);

impl Talkgroup {
    /// The talkgroups, 1–16: talkgroup n is RTP 239.73.16.n (04 §9), and there are 16 (04 §9,
    /// 07 §7.1).
    pub(crate) const RANGE: RangeInclusive<u8> = 1..=16;

    /// The value `n`, if it is in range.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn new(n: u8) -> Option<Self> {
        match NonZeroU8::new(n) {
            Some(talkgroup) if n >= *Self::RANGE.start() && n <= *Self::RANGE.end() => {
                Some(Self(talkgroup))
            }
            _ => None,
        }
    }

    /// The talkgroup's number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0.get()
    }
}

impl TryFrom<i64> for Talkgroup {
    type Error = TalkgroupError;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        u8::try_from(value)
            .ok()
            .filter(|n| Self::RANGE.contains(n))
            .and_then(NonZeroU8::new)
            .map(Self)
            .ok_or(TalkgroupError(value))
    }
}

impl fmt::Display for Talkgroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TG{}", self.0)
    }
}

/// A talkgroup outside 1–16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error(
    "a talkgroup is {min}–{max}, got {0}",
    min = Talkgroup::RANGE.start(),
    max = Talkgroup::RANGE.end()
)]
pub struct TalkgroupError(i64);

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::two_words("gateway-failover", true)]
    #[case::one_word("chain", true)]
    #[case::a_word_and_a_number("dense-50", true)]
    #[case::one_letter("x", true)]
    #[case::empty("", false)]
    #[case::a_capital("Chain", false)]
    #[case::a_trailing_hyphen("chain-", false)]
    #[case::a_leading_hyphen("-chain", false)]
    #[case::two_hyphens("chain--k", false)]
    #[case::a_space("chain k", false)]
    #[case::an_underscore("chain_k", false)]
    #[case::a_letter_beyond_ascii("chaîne", false)]
    #[case::a_path("../x", false)]
    fn scenario_names_are_hyphenated_lowercase_words(#[case] name: &str, #[case] valid: bool) {
        assert_eq!(ScenarioName::try_from(name.to_owned()).is_ok(), valid);
    }

    #[test]
    fn a_scenario_name_is_at_most_its_bytes() {
        let longest = "a".repeat(NAME_MAX_BYTES);
        assert!(ScenarioName::try_from(longest.clone()).is_ok());
        assert!(ScenarioName::try_from(longest + "a").is_err());
    }

    #[test]
    fn a_name_is_the_given_one_or_its_default_and_no_two_are_the_same() {
        let mut names = Names::new();
        for (given, default, expected) in [
            (Some("cut"), "probe-1", Ok("cut")),
            (None, "probe-2", Ok("probe-2")),
            (Some("cut"), "probe-3", Err("cut")),
            (Some("probe-5"), "probe-4", Ok("probe-5")),
            (None, "probe-5", Err("probe-5")),
            (Some("probe-2"), "probe-6", Err("probe-2")),
            (None, "probe-7", Ok("probe-7")),
        ] {
            let name = names.name(given.map(str::to_owned), || default.to_owned());
            assert_eq!(
                name.as_deref().map_err(String::as_str),
                expected,
                "{given:?}, else {default}"
            );
        }
    }

    #[rstest]
    #[case::in_a_directory("routes/convoy.geojson", Some("routes/convoy.geojson"))]
    #[case::beside_the_scenario("route.geojson", Some("route.geojson"))]
    #[case::with_a_dot_and_a_double_slash(
        "./routes//convoy.geojson",
        Some("routes/convoy.geojson")
    )]
    #[case::with_a_dot_inside("routes/./convoy.geojson", Some("routes/convoy.geojson"))]
    #[case::a_trailing_slash("routes/", Some("routes"))]
    #[case::two_dots_in_a_name("..geojson", Some("..geojson"))]
    #[case::absolute("/srv/routes/convoy.geojson", None)]
    #[case::absolute_with_a_double_slash("//convoy.geojson", None)]
    #[case::above_the_directory("../convoy.geojson", None)]
    #[case::up_and_down_again("routes/../convoy.geojson", None)]
    #[case::up_at_the_end("routes/..", None)]
    #[case::empty("", None)]
    #[case::the_directory_itself(".", None)]
    #[case::the_directory_itself_with_a_slash("./", None)]
    fn a_route_file_is_a_path_within_the_scenarios_directory(
        #[case] file: &str,
        #[case] kept: Option<&str>,
    ) {
        let route = RouteFile::try_from(file.to_owned());
        assert_eq!(
            route.as_ref().ok().map(RouteFile::as_path),
            kept.map(Path::new)
        );
        if let Err(error) = route {
            assert_eq!(
                error.to_string(),
                format!(
                    "a route file is a path within the scenario's directory: relative, \
                     without `..`, got {file:?}"
                )
            );
        }
    }

    #[rstest]
    #[case::a_word("twenty", "\"twenty\" is not a whole number")]
    #[case::a_fraction("1.5", "\"1.5\" is not a whole number")]
    #[case::nothing("", "\"\" is not a whole number")]
    #[case::zero("0", "a run has 1–254 nodes, one per node ID, got 0")]
    #[case::negative("-1", "a run has 1–254 nodes, one per node ID, got -1")]
    #[case::beyond_a_u64(
        "99999999999999999999",
        "a run has 1–254 nodes, one per node ID, got 99999999999999999999"
    )]
    fn a_count_that_is_not_a_number_says_so(#[case] text: &str, #[case] message: &str) {
        let error = text.parse::<NodeCount>().expect_err(text);
        assert_eq!(error.to_string(), message);
    }

    #[rstest]
    #[case::one(1, true)]
    #[case::fifty(50, true)]
    #[case::every_node_id(254, true)]
    #[case::zero(0, false)]
    #[case::more_than_the_node_ids(255, false)]
    #[case::beyond_a_byte(257, false)]
    #[case::negative(-1, false)]
    #[case::the_smallest_i64(i64::MIN, false)]
    fn a_node_count_is_one_to_the_number_of_node_ids(#[case] n: i64, #[case] valid: bool) {
        assert_eq!(NodeCount::try_from(n).is_ok(), valid);
    }

    #[test]
    fn a_node_count_reads_from_its_digits() {
        assert_eq!("20".parse::<NodeCount>().map(NodeCount::get), Ok(20));
        assert!("twenty".parse::<NodeCount>().is_err());
        assert!("99999999999999999999".parse::<NodeCount>().is_err());
    }

    #[test]
    #[should_panic(expected = "NodeCount must be in NodeCount::RANGE")]
    fn a_node_count_for_a_test_panics_outside_its_range() {
        let count = crate::testing::node_count(255);
        unreachable!("{count} was built");
    }

    /// What a conversion's value prints as, or its error.
    fn text(
        value: Result<impl std::fmt::Display, impl std::error::Error>,
    ) -> Result<String, String> {
        value.map(|v| v.to_string()).map_err(|e| e.to_string())
    }

    /// The values beyond each storage type are ones a truncating cast would wrap into the range:
    /// 65 600 to 64, 2³² + 1 to 1, 259 to 3; -1 to 2³² − 1 for a response.
    #[rstest]
    #[case::a_node_count(text(NodeCount::try_from(20)), Ok("20"))]
    #[case::too_many_nodes(
        text(NodeCount::try_from(255)),
        Err("a run has 1–254 nodes, one per node ID, got 255")
    )]
    #[case::a_datagram_size(text(DatagramSize::try_from(578)), Ok("578 B"))]
    #[case::a_datagram_larger_than_a_frame(
        text(DatagramSize::try_from(1473)),
        Err("a datagram is 24–1472 bytes (one 1500-byte frame), got 1473")
    )]
    #[case::a_datagram_larger_than_a_u16(
        text(DatagramSize::try_from(65_600)),
        Err("a datagram is 24–1472 bytes (one 1500-byte frame), got 65600")
    )]
    #[case::a_negative_datagram(
        text(DatagramSize::try_from(-1)),
        Err("a datagram is 24–1472 bytes (one 1500-byte frame), got -1")
    )]
    #[case::a_response_size(text(ResponseSize::try_from(16_384)), Ok("16384 B"))]
    #[case::an_empty_response(
        text(ResponseSize::try_from(0)),
        Err("a response is 1 to 4294967295 bytes, got 0")
    )]
    #[case::a_response_larger_than_a_u32(
        text(ResponseSize::try_from(1 << 32)),
        Err("a response is 1 to 4294967295 bytes, got 4294967296")
    )]
    #[case::a_response_a_byte_larger_than_a_u32(
        text(ResponseSize::try_from((1 << 32) + 1)),
        Err("a response is 1 to 4294967295 bytes, got 4294967297")
    )]
    #[case::a_negative_response(
        text(ResponseSize::try_from(-1)),
        Err("a response is 1 to 4294967295 bytes, got -1")
    )]
    #[case::a_talkgroup(text(Talkgroup::try_from(3)), Ok("TG3"))]
    #[case::a_talkgroup_above_16(text(Talkgroup::try_from(17)), Err("a talkgroup is 1–16, got 17"))]
    #[case::a_talkgroup_larger_than_a_byte(
        text(Talkgroup::try_from(259)),
        Err("a talkgroup is 1–16, got 259")
    )]
    #[case::a_negative_talkgroup(text(Talkgroup::try_from(-1)), Err("a talkgroup is 1–16, got -1"))]
    fn a_bounded_value_prints_in_its_unit_or_says_its_bounds(
        #[case] shown: Result<String, String>,
        #[case] expected: Result<&str, &str>,
    ) {
        assert_eq!(shown, expected.map(str::to_owned).map_err(str::to_owned));
    }

    /// `new` checks the range in a `const fn`, `TryFrom` with `contains`: both take the same
    /// values, the plan's.
    #[test]
    fn a_byte_is_a_node_count_or_a_talkgroup_through_new_and_try_from_exactly_when_in_range() {
        for n in 0..=u8::MAX {
            let wide = i64::from(n);
            assert_eq!(
                NodeCount::new(n).map(NodeCount::get),
                (1..=254).contains(&n).then_some(n),
                "{n}"
            );
            assert_eq!(NodeCount::try_from(wide).ok(), NodeCount::new(n), "{n}");
            assert_eq!(
                Talkgroup::new(n).map(Talkgroup::get),
                (1..=16).contains(&n).then_some(n),
                "{n}"
            );
            assert_eq!(Talkgroup::try_from(wide).ok(), Talkgroup::new(n), "{n}");
        }
    }

    /// As for the bytes above.
    #[test]
    fn a_u16_is_a_datagram_size_through_new_and_try_from_exactly_when_it_is_24_to_1472() {
        for n in 0..=u16::MAX {
            assert_eq!(
                DatagramSize::new(n).map(DatagramSize::get),
                (24..=1472).contains(&n).then_some(n),
                "{n}"
            );
            assert_eq!(
                DatagramSize::try_from(i64::from(n)).ok(),
                DatagramSize::new(n),
                "{n}"
            );
        }
    }

    /// As for the bytes above, at the ends of a `u32`.
    #[rstest]
    #[case::zero(0, false)]
    #[case::one_byte(1, true)]
    #[case::the_largest_u32(u32::MAX, true)]
    fn a_u32_is_a_response_size_through_new_and_try_from_exactly_when_it_is_not_0(
        #[case] n: u32,
        #[case] valid: bool,
    ) {
        assert_eq!(
            ResponseSize::new(n).map(ResponseSize::get),
            valid.then_some(n)
        );
        assert_eq!(
            ResponseSize::try_from(i64::from(n)).ok(),
            ResponseSize::new(n)
        );
    }

    #[test]
    fn an_absent_bounded_value_takes_no_more_room_than_one() {
        assert_eq!(size_of::<Option<NodeCount>>(), 1);
        assert_eq!(size_of::<Option<Talkgroup>>(), 1);
        assert_eq!(size_of::<Option<DatagramSize>>(), 2);
        assert_eq!(size_of::<Option<ResponseSize>>(), 4);
    }

    #[rstest]
    #[case::a_node_count(
        text(serde_json::from_str::<NodeCount>("255")),
        "a run has 1–254 nodes, one per node ID, got 255"
    )]
    #[case::a_datagram_size(
        text(serde_json::from_str::<DatagramSize>("23")),
        "a datagram is 24–1472 bytes (one 1500-byte frame), got 23"
    )]
    #[case::a_response_size(
        text(serde_json::from_str::<ResponseSize>("0")),
        "a response is 1 to 4294967295 bytes, got 0"
    )]
    #[case::a_talkgroup(
        text(serde_json::from_str::<Talkgroup>("17")),
        "a talkgroup is 1–16, got 17"
    )]
    #[case::a_scenario_name(
        text(serde_json::from_str::<ScenarioName>(r#""Mixed""#)),
        "a scenario name is lowercase letters and digits in words joined by single hyphens, at \
         most 255 bytes: \"Mixed\""
    )]
    #[case::a_flow_name(
        text(serde_json::from_str::<FlowName>(r#""squad_ptt""#)),
        "a flow name is lowercase letters and digits in words joined by single hyphens, at most \
         251 bytes: \"squad_ptt\""
    )]
    fn deserializing_a_value_runs_its_check(
        #[case] result: Result<String, String>,
        #[case] message: &str,
    ) {
        assert_eq!(result, Err(message.to_owned()));
    }
}
