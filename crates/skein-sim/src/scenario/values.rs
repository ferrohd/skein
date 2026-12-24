// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The values of a scenario file that only the scenario has, each valid by construction:
//! deserializing one runs its check, so the TOML parser reports a bad value at its position. The
//! values it shares with the model are in [`crate::units`], [`crate::geo`] and [`crate::ids`].

use std::fmt;
use std::num::{IntErrorKind, NonZeroU8, ParseIntError};
use std::str::FromStr;

use serde::Deserialize;
use skein_common::config::NodeId;
use thiserror::Error;

/// Longest scenario name: one path component of the report directory (08 §2.6), `NAME_MAX` on
/// Linux.
pub(super) const NAME_MAX_BYTES: usize = 255;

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
