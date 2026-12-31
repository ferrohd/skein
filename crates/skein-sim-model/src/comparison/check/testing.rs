// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only tests use of this module's types, this crate's and other crates' (feature
//! `test-util`): no binary compiles it.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use super::{Comparisons, ComparisonsLoadError};

#[cfg(test)]
use super::{ComparisonProblem, ComparisonsError, InvalidComparisons};

impl Comparisons {
    /// Checks the comparison `text`, for tests (feature `test-util`): as [`Self::load`] checks a
    /// file's, as if the file were `comparison.toml`, its scenario files those of `files` by their
    /// paths.
    ///
    /// # Errors
    /// [`ComparisonsLoadError::Invalid`] when the text is not a valid comparison file.
    pub fn from_text(text: &str, files: &[(&str, &str)]) -> Result<Self, ComparisonsLoadError> {
        let files: BTreeMap<PathBuf, &str> = files
            .iter()
            .map(|&(path, text)| (PathBuf::from(path), text))
            .collect();
        Self::parse(text, Path::new(""), &mut |file| {
            files
                .get(file)
                .map(|&text| text.to_owned())
                .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, file.display().to_string()))
        })
        .map_err(|error| {
            ComparisonsLoadError::invalid(Path::new("comparison.toml"), text.to_owned(), error)
        })
    }
}

#[cfg(test)]
impl ComparisonsLoadError {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Read { .. } => "comparison-unreadable",
            Self::Invalid(invalid) => match invalid.error {
                ComparisonsError::Toml(_) => "comparison-toml-invalid",
                ComparisonsError::Invalid(_) => "comparison-invalid",
            },
        }
    }
}

#[cfg(test)]
impl InvalidComparisons {
    /// The problems' kinds, in the file's order, which the tests compare; one for a TOML error.
    pub(crate) fn kinds(&self) -> Vec<&'static str> {
        match &self.error {
            ComparisonsError::Toml(_) => vec!["toml"],
            ComparisonsError::Invalid(problems) => problems.iter().map(|p| p.kind.kind()).collect(),
        }
    }
}

#[cfg(test)]
impl ComparisonProblem {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    pub(super) const fn kind(&self) -> &'static str {
        match self {
            Self::Scenario { .. } => "variant-scenario-invalid",
            Self::SameScenario { .. } => "variant-same-scenario",
            Self::Misfit { .. } => "variant-misfit",
            Self::Unused(_) => "variant-unused",
            Self::NoCompares => "no-compares",
            Self::NotAVariant(_) => "not-a-variant",
            Self::NoBaselines => "no-baselines",
            Self::BaselineIsVariant(_) => "baseline-is-variant",
            Self::BaselineTwice(_) => "baseline-twice",
            Self::NotForSamples { .. } => "aggregation-not-for-samples",
            Self::Selection { source, .. } => source.kind(),
            Self::NameTaken(_) => "compare-name-taken",
        }
    }
}
