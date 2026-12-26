// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The values of a scenario file that only the scenario has, each valid by construction:
//! deserializing one runs its check, so the TOML parser reports a bad value at its position. The
//! values it shares with the model are in [`crate::units`], [`crate::geo`] and [`crate::ids`].
//! The first layer of the scenario: nothing here uses the rest of it.

use std::collections::BTreeSet;
use std::fmt;
use std::marker::PhantomData;
use std::num::{IntErrorKind, ParseIntError};
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use serde::de::{self, Unexpected, Visitor};
use serde::{Deserialize, Serialize};
use skein_common::identity::{NODE_ID_MAX, NODE_ID_MIN};
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// `NAME_MAX` (`include/uapi/linux/limits.h`): the longest scenario name, one path component of the
/// report directory (08 §2.6); a flow's and an assert's file names are as long at most.
pub(super) const NAME_MAX_BYTES: usize = 255;

skein_common::word_name! {
    /// The scenario's name: lowercase letters and digits in words joined by single hyphens, at
    /// most 255 bytes. It names the report directory `sim/reports/<name>/` (08 §2.6). It is
    /// written as the name.
    #[derive(Serialize)]
    pub struct ScenarioName(String): len <= NAME_MAX_BYTES;
    pub fn as_str;
    /// A scenario name that is not a lowercase, hyphenated word list of at most 255 bytes.
    #[error(
        "a scenario name is lowercase letters and digits in words joined by single hyphens, \
         at most {NAME_MAX_BYTES} bytes: {0:?}"
    )]
    pub struct ScenarioNameError(String);
}

skein_common::ranged! {
    /// The number of nodes of a run, 1 to the number of node IDs (254, 04 §9): each node has its
    /// own. Node IDs start at 1, so the counts are the node IDs' range.
    pub struct NodeCount(u8): NODE_ID_MIN..=NODE_ID_MAX, display "{}";
    /// The count.
    pub const fn get;
    TryFrom<i64, Error = NodeCountError> = |n| NodeCountError::OutOfRange(n.to_string());
}

/// Text or a number that is not a node count.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NodeCountError {
    /// A whole number below 1 or above the number of node IDs, as written.
    #[error("a run has {NODE_ID_MIN}–{NODE_ID_MAX} nodes, one per node ID, got {0}")]
    OutOfRange(String),
    /// Not a whole number.
    #[error("{0:?} is not a whole number")]
    NotANumber(String, #[source] ParseIntError),
}

impl NodeCount {
    /// The count of `len` things, if it is a node count.
    pub(super) fn of_len(len: usize) -> Option<Self> {
        u8::try_from(len).ok().and_then(Self::new)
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
}

impl TextForm for TrafficKind {
    const WHAT: &'static str = "traffic kind";
}

/// A probe packet's UDP payload, 64 bytes (ADR-110): small, so the probe barely loads the path it
/// measures.
pub const PROBE_SIZE: DatagramSize = DatagramSize::constant(64);

/// The generators' header at the start of every datagram (ADR-110): the smallest datagram.
pub const DATAGRAM_HEADER_BYTES: u16 = 24;
/// The largest datagram: a packet of `bat0`'s MTU ([`BAT0_MTU`](skein_common::mtu::BAT0_MTU),
/// 04 §4.3) less the IPv4 (20 B) and UDP (8 B) headers, so no datagram is fragmented. skein-sim
/// checks it against the headers' cited sizes.
pub const DATAGRAM_MAX_BYTES: u16 = 1472;

skein_common::ranged! {
    /// A UDP datagram's payload, [`DATAGRAM_HEADER_BYTES`] to [`DATAGRAM_MAX_BYTES`] bytes.
    pub struct DatagramSize(u16): DATAGRAM_HEADER_BYTES..=DATAGRAM_MAX_BYTES, display "{} B";
    /// The payload's bytes.
    pub const fn get;
    /// A datagram size outside [`DATAGRAM_HEADER_BYTES`]–[`DATAGRAM_MAX_BYTES`].
    #[error(
        "a datagram is {DATAGRAM_HEADER_BYTES}–{DATAGRAM_MAX_BYTES} bytes (one 1500-byte frame), \
         got {0}"
    )]
    pub struct DatagramSizeError(i64);
}

/// The largest TLS response, bytes: 2³² − 1 (ADR-126 item 1).
const RESPONSE_MAX_BYTES: u32 = u32::MAX;

skein_common::ranged! {
    /// A TLS session's response (ADR-126): what the server sends after the request, 1 byte or
    /// more.
    pub struct ResponseSize(u32): 1..=RESPONSE_MAX_BYTES, display "{} B";
    /// The response's bytes.
    pub const fn get;
    /// A response size below 1 byte, or beyond a `u32`.
    #[error("a response is 1 to {RESPONSE_MAX_BYTES} bytes, got {0}")]
    pub struct ResponseSizeError(i64);
}

/// What a flow's file name adds to its name: its rows are CSV (ADR-110).
const FLOW_FILE_SUFFIX: &str = ".csv";

/// The longest flow name, whose file name ([`FlowName::file_name`]) is one path component.
const FLOW_NAME_MAX_BYTES: usize = NAME_MAX_BYTES - FLOW_FILE_SUFFIX.len();

skein_common::word_name! {
    /// A flow's name: lowercase letters and digits in words joined by single hyphens, as a
    /// scenario's, at most 251 bytes (`NAME_MAX` less `.csv`). It names the flow's CSV file
    /// (ADR-110).
    pub struct FlowName(String): len <= FLOW_NAME_MAX_BYTES;
    #[cfg(test)]
    pub(crate) fn as_str;
    /// A flow name that is not a lowercase, hyphenated word list, or too long.
    #[error(
        "a flow name is lowercase letters and digits in words joined by single hyphens, \
         at most {FLOW_NAME_MAX_BYTES} bytes: {0:?}"
    )]
    pub struct FlowNameError(String);
}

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
pub(super) fn default_name(kind: &'static str, position: usize) -> String {
    format!("{}-{position}", kind.replace('_', "-"))
}

/// The names of a scenario's flows, or of its asserts, as their checks go through them: each one's
/// given or its default, and no two the same.
#[derive(Debug)]
pub(super) struct Names<T>(BTreeSet<T>);

impl<T: Clone + Ord> Names<T> {
    /// None yet.
    pub(super) const fn new() -> Self {
        Self(BTreeSet::new())
    }

    /// The next one's name: `given`, or `default` without one.
    ///
    /// # Errors
    /// The name, when an earlier one has it.
    pub(super) fn name(&mut self, given: Option<T>, default: impl FnOnce() -> T) -> Result<T, T> {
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
    skein_common::getters! {
        /// The path, relative.
        pub fn as_path(&self) -> &Path = &self.0;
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

/// Lowest talkgroup (04 §9: talkgroup n → RTP 239.73.16.n).
const TALKGROUP_MIN: u8 = 1;
/// Highest talkgroup (04 §9, 07 §7.1: 16 talkgroups).
const TALKGROUP_MAX: u8 = 16;

skein_common::ranged! {
    /// A PTT talkgroup, 1–16 (04 §9).
    pub struct Talkgroup(u8): TALKGROUP_MIN..=TALKGROUP_MAX, display "TG{}";
    /// The talkgroup's number.
    pub const fn get;
    /// A talkgroup outside 1–16.
    #[error("a talkgroup is {TALKGROUP_MIN}–{TALKGROUP_MAX}, got {0}")]
    pub struct TalkgroupError(i64);
}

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
    #[case::negative(-1, false)]
    fn a_node_count_is_one_to_the_number_of_node_ids(#[case] n: i64, #[case] valid: bool) {
        assert_eq!(NodeCount::try_from(n).is_ok(), valid);
    }

    #[test]
    fn a_node_count_reads_from_its_digits() {
        assert_eq!("20".parse::<NodeCount>().map(NodeCount::get), Ok(20));
        assert!("twenty".parse::<NodeCount>().is_err());
        assert!("99999999999999999999".parse::<NodeCount>().is_err());
    }

    /// What a conversion's value prints as, or its error.
    fn text(
        value: Result<impl std::fmt::Display, impl std::error::Error>,
    ) -> Result<String, String> {
        value.map(|v| v.to_string()).map_err(|e| e.to_string())
    }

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
    #[case::a_response_size(text(ResponseSize::try_from(16_384)), Ok("16384 B"))]
    #[case::an_empty_response(
        text(ResponseSize::try_from(0)),
        Err("a response is 1 to 4294967295 bytes, got 0")
    )]
    #[case::a_response_larger_than_a_u32(
        text(ResponseSize::try_from(1 << 32)),
        Err("a response is 1 to 4294967295 bytes, got 4294967296")
    )]
    #[case::a_talkgroup(text(Talkgroup::try_from(3)), Ok("TG3"))]
    #[case::a_talkgroup_above_16(text(Talkgroup::try_from(17)), Err("a talkgroup is 1–16, got 17"))]
    fn a_bounded_value_prints_in_its_unit_or_says_its_bounds(
        #[case] shown: Result<String, String>,
        #[case] expected: Result<&str, &str>,
    ) {
        assert_eq!(shown, expected.map(str::to_owned).map_err(str::to_owned));
    }
}
