// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A comparison file's names: its own, its variants' and its comparisons'. Each is lowercase
//! letters and digits in words joined by single hyphens, as a scenario's.

use std::fmt;

use skein_common::name::is_word_list;
use thiserror::Error;

use crate::scenario::{MetricKind, NAME_MAX_BYTES, default_name};

/// A comparison file's name, which names its report's directory as a scenario's names its runs'.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct ComparisonName(String);

impl ComparisonName {
    /// The name.
    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl TryFrom<String> for ComparisonName {
    type Error = ComparisonNameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.len() <= NAME_MAX_BYTES && is_word_list(name.as_bytes()) {
            Ok(Self(name))
        } else {
            Err(ComparisonNameError(name))
        }
    }
}

impl fmt::Display for ComparisonName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A comparison file's name that is not a lowercase, hyphenated word list, or too long.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a comparison file's name is lowercase letters and digits in words joined by single hyphens, \
     at most {NAME_MAX_BYTES} bytes: {0:?}"
)]
pub struct ComparisonNameError(String);

/// A variant's name, a key of the file's `[variants]`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct VariantName(String);

impl VariantName {
    /// The name.
    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl TryFrom<String> for VariantName {
    type Error = VariantNameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.len() <= NAME_MAX_BYTES && is_word_list(name.as_bytes()) {
            Ok(Self(name))
        } else {
            Err(VariantNameError(name))
        }
    }
}

impl fmt::Display for VariantName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A variant's name that is not a lowercase, hyphenated word list, or too long.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a variant's name is lowercase letters and digits in words joined by single hyphens, at most \
     {NAME_MAX_BYTES} bytes: {0:?}"
)]
pub struct VariantNameError(String);

/// What a comparison's plot file name adds to its name: the plot is SVG (ADR-135).
const PLOT_FILE_SUFFIX: &str = ".svg";

/// The longest comparison name, whose plot's file name ([`CompareName::plot_file_name`]) is one
/// path component.
const COMPARE_NAME_MAX_BYTES: usize = NAME_MAX_BYTES - PLOT_FILE_SUFFIX.len();

/// A `[[compare]]` table's name, as an assert's: without one, `<metric>-<n>`, the metric with
/// hyphens for underscores, n its position among the tables from 1 (`throughput-mbps-1`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(try_from = "String")]
pub struct CompareName(String);

impl CompareName {
    /// The name.
    #[must_use]
    pub const fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// The name of its plot's file in the report's `plots/`: `<name>.svg`, at most `NAME_MAX`
    /// bytes.
    #[must_use]
    pub fn plot_file_name(&self) -> String {
        format!("{}{PLOT_FILE_SUFFIX}", self.0)
    }

    /// The name of a table without one.
    pub(super) fn default_for(metric: MetricKind, position: usize) -> Self {
        Self(default_name(metric.into(), position))
    }
}

impl TryFrom<String> for CompareName {
    type Error = CompareNameError;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        if name.len() <= COMPARE_NAME_MAX_BYTES && is_word_list(name.as_bytes()) {
            Ok(Self(name))
        } else {
            Err(CompareNameError(name))
        }
    }
}

impl fmt::Display for CompareName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A comparison's name that is not a lowercase, hyphenated word list, or too long.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "a comparison's name is lowercase letters and digits in words joined by single hyphens, at \
     most {COMPARE_NAME_MAX_BYTES} bytes: {0:?}"
)]
pub struct CompareNameError(String);
