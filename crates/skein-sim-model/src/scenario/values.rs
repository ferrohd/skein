// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The values of a scenario file that only the scenario has, each valid by construction:
//! deserializing one runs its check, so the TOML parser reports a bad value at its position. The
//! values it shares with the model are in [`crate::units`], [`crate::geo`] and [`crate::ids`].
//! The first layer of the scenario: nothing here uses the rest of it.

use std::fmt;
use std::num::{IntErrorKind, NonZeroU8, NonZeroU32, ParseIntError};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// `NAME_MAX` (`include/uapi/linux/limits.h`): the longest scenario name, one path component of the
/// report directory (08 §2.6); a flow's and an assert's file names are as long at most.
pub(super) const NAME_MAX_BYTES: usize = 255;

/// The scenario's name: lowercase letters and digits in words joined by single hyphens, at most 255
/// bytes. It names the report directory `sim/reports/<name>/` (08 §2.6). It is written as the
/// name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    pub fn as_str(&self) -> &str {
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

/// A traffic kind. The text form is its name in a scenario file (`kind = "…"`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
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
}

impl TextForm for TrafficKind {
    const WHAT: &'static str = "traffic kind";
}

/// A probe packet's UDP payload, 64 bytes (ADR-110): small, so the probe barely loads the path it
/// measures.
pub const PROBE_SIZE: DatagramSize = DatagramSize(64);

/// The generators' header at the start of every datagram (ADR-110): the smallest datagram.
pub const DATAGRAM_HEADER_BYTES: u16 = 24;
/// The largest datagram: a packet of `bat0`'s MTU ([`BAT0_MTU`](skein_common::mtu::BAT0_MTU),
/// 04 §4.3) less the IPv4 (20 B) and UDP (8 B) headers, so no datagram is fragmented. skein-sim
/// checks it against the headers' cited sizes.
pub const DATAGRAM_MAX_BYTES: u16 = 1472;

/// A UDP datagram's payload, [`DATAGRAM_HEADER_BYTES`] to [`DATAGRAM_MAX_BYTES`] bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct DatagramSize(u16);

/// A datagram size outside [`DATAGRAM_HEADER_BYTES`]–[`DATAGRAM_MAX_BYTES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error(
    "a datagram is {DATAGRAM_HEADER_BYTES}–{DATAGRAM_MAX_BYTES} bytes (one 1500-byte frame), \
     got {0}"
)]
pub struct DatagramSizeError(i64);

impl DatagramSize {
    /// The payload's bytes.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl TryFrom<i64> for DatagramSize {
    type Error = DatagramSizeError;

    fn try_from(n: i64) -> Result<Self, Self::Error> {
        u16::try_from(n)
            .ok()
            .filter(|n| (DATAGRAM_HEADER_BYTES..=DATAGRAM_MAX_BYTES).contains(n))
            .map(Self)
            .ok_or(DatagramSizeError(n))
    }
}

impl fmt::Display for DatagramSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} B", self.0)
    }
}

/// A TLS session's response (ADR-126): what the server sends after the request, 1 byte or more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct ResponseSize(NonZeroU32);

/// A response size below 1 byte, or beyond a `u32`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a response is 1 to {max} bytes, got {0}", max = u32::MAX)]
pub struct ResponseSizeError(i64);

impl ResponseSize {
    /// The response's bytes.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }
}

impl TryFrom<i64> for ResponseSize {
    type Error = ResponseSizeError;

    fn try_from(n: i64) -> Result<Self, Self::Error> {
        u32::try_from(n)
            .ok()
            .and_then(NonZeroU32::new)
            .map(Self)
            .ok_or(ResponseSizeError(n))
    }
}

impl fmt::Display for ResponseSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} B", self.0)
    }
}

/// What a flow's file name adds to its name: its rows are CSV (ADR-110).
const FLOW_FILE_SUFFIX: &str = ".csv";

/// The longest flow name, whose file name ([`FlowName::file_name`]) is one path component.
const FLOW_NAME_MAX_BYTES: usize = NAME_MAX_BYTES - FLOW_FILE_SUFFIX.len();

/// A flow's name: lowercase letters and digits in words joined by single hyphens, as a scenario's,
/// at most 251 bytes (`NAME_MAX` less `.csv`). It names the flow's CSV file (ADR-110).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct FlowName(String);

/// A flow name that is not a lowercase, hyphenated word list, or too long.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a flow name is lowercase letters and digits in words joined by single hyphens, \
     at most {FLOW_NAME_MAX_BYTES} bytes: {0:?}"
)]
pub struct FlowNameError(String);

impl FlowName {
    /// The name.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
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
        let kind: &'static str = kind.into();
        Self(format!("{}-{position}", kind.replace('_', "-")))
    }
}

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
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Deserialize,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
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

/// Lowest talkgroup (04 §9: talkgroup n → RTP 239.73.16.n).
const TALKGROUP_MIN: u8 = 1;
/// Highest talkgroup (04 §9, 07 §7.1: 16 talkgroups).
const TALKGROUP_MAX: u8 = 16;

/// A PTT talkgroup, 1–16 (04 §9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct Talkgroup(u8);

/// A talkgroup outside 1–16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a talkgroup is {TALKGROUP_MIN}–{TALKGROUP_MAX}, got {0}")]
pub struct TalkgroupError(i64);

impl Talkgroup {
    /// The talkgroup's number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl TryFrom<i64> for Talkgroup {
    type Error = TalkgroupError;

    fn try_from(n: i64) -> Result<Self, Self::Error> {
        u8::try_from(n)
            .ok()
            .filter(|n| (TALKGROUP_MIN..=TALKGROUP_MAX).contains(n))
            .map(Self)
            .ok_or(TalkgroupError(n))
    }
}

impl fmt::Display for Talkgroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TG{}", self.0)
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
    fn a_route_file_is_a_path_within_the_scenarios_directory() {
        for (file, kept) in [
            ("routes/convoy.geojson", Some("routes/convoy.geojson")),
            ("route.geojson", Some("route.geojson")),
            ("./routes//convoy.geojson", Some("routes/convoy.geojson")),
            ("routes/./convoy.geojson", Some("routes/convoy.geojson")),
            ("routes/", Some("routes")),
            ("..geojson", Some("..geojson")),
            ("/srv/routes/convoy.geojson", None),
            ("//convoy.geojson", None),
            ("../convoy.geojson", None),
            ("routes/../convoy.geojson", None),
            ("routes/..", None),
            ("", None),
            (".", None),
            ("./", None),
        ] {
            let route = RouteFile::try_from(file.to_owned());
            assert_eq!(
                route.as_ref().ok().map(RouteFile::as_path),
                kept.map(Path::new),
                "{file:?}"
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
}
