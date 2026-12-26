// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Errors of a scenario file, reported at their place: `path:line:column: message`.

use std::fmt;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::{Problem, ScenarioError};

/// Why a scenario file cannot be used.
#[derive(Debug, Error)]
pub enum LoadError {
    /// The file cannot be read.
    #[error("cannot read {}", path.display())]
    Read {
        /// The scenario file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The file is not a valid scenario.
    #[error(transparent)]
    Invalid(Box<InvalidScenario>),
}

impl LoadError {
    pub(super) fn invalid(path: &Path, text: String, error: ScenarioError) -> Self {
        Self::Invalid(Box::new(InvalidScenario {
            path: path.to_owned(),
            text,
            error,
        }))
    }

    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Read { .. } => "scenario-unreadable",
            Self::Invalid(invalid) => invalid.error.kind(),
        }
    }
}

/// A scenario file that is not a valid scenario. Its display names the file and gives each
/// problem on its own line, with its line and column: `path:line:column: message`.
#[derive(Debug, Error)]
#[error("{}", Located { path, text, error })]
pub struct InvalidScenario {
    path: PathBuf,
    text: String,
    #[source]
    error: ScenarioError,
}

impl InvalidScenario {
    skein_common::getters! {
        /// The scenario file.
        pub fn path(&self) -> &Path = &self.path;
    }
}

/// A scenario error with its file and text, displayed one problem per line.
struct Located<'a> {
    path: &'a Path,
    text: &'a str,
    error: &'a ScenarioError,
}

impl fmt::Display for Located<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.error {
            ScenarioError::Toml(e) => self.line(f, e.span(), &e.message()),
            ScenarioError::Invalid(problems) => {
                for (i, problem) in problems.iter().enumerate() {
                    if i > 0 {
                        writeln!(f)?;
                    }
                    self.line(f, problem.span(), &describe(problem))?;
                }
                Ok(())
            }
        }
    }
}

impl Located<'_> {
    fn line(
        &self,
        f: &mut fmt::Formatter<'_>,
        span: Option<Range<usize>>,
        message: &dyn fmt::Display,
    ) -> fmt::Result {
        let path = self.path.display();
        match span {
            Some(span) => {
                let (line, column) = line_column(self.text, span.start);
                write!(f, "{path}:{line}:{column}: {message}")
            }
            None => write!(f, "{path}: {message}"),
        }
    }
}

/// A problem with its cause, if it has one: "what: why".
fn describe(problem: &Problem) -> String {
    let mut text = problem.to_string();
    let mut cause = std::error::Error::source(problem.kind());
    while let Some(c) = cause {
        text.push_str(": ");
        text.push_str(&c.to_string());
        cause = c.source();
    }
    text
}

/// The 1-based line and column (in characters) of byte `offset` of `text`.
pub(super) fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let before = text.get(..offset).unwrap_or(text);
    let line = before.matches('\n').count().saturating_add(1);
    let column = before
        .rsplit('\n')
        .next()
        .map_or(0, |last| last.chars().count())
        .saturating_add(1);
    (line, column)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::the_start(0, (1, 1))]
    #[case::within_the_first_line(4, (1, 5))]
    #[case::the_start_of_the_second_line(6, (2, 1))]
    #[case::after_two_letters_of_two_bytes(13, (2, 6))]
    fn positions_are_one_based_lines_and_columns_in_characters(
        #[case] offset: usize,
        #[case] expected: (usize, usize),
    ) {
        let text = "a = 1\nnämë = 2\n";
        assert_eq!(line_column(text, offset), expected);
    }
}
