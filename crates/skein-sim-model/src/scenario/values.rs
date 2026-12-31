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
            .and_then(Self::new)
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
            .and_then(Self::new)
            .ok_or(DatagramSizeError(value))
    }
}

/// The payload's bytes, which are never 0.
impl From<DatagramSize> for NonZeroU16 {
    fn from(size: DatagramSize) -> Self {
        size.0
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
            .and_then(Self::new)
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
            .and_then(Self::new)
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
mod testing;
#[cfg(test)]
mod tests;
