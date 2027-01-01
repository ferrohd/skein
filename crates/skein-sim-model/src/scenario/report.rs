// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Errors of a scenario file, reported at their place: `path:line:column: message`.

use std::fmt;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};

use skein_common::error::{ErrorChain, HasKind};
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::ScenarioError;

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
    pub(crate) fn invalid(path: &Path, text: String, error: ScenarioError) -> Self {
        Self::Invalid(Box::new(InvalidScenario {
            path: path.to_owned(),
            text,
            error,
        }))
    }
}

impl HasKind for LoadError {
    type Kind = LoadErrorKind;

    /// A scenario's own error reaches logs and metrics only inside this one, so its two kinds are
    /// among these (ADR-216).
    fn kind(&self) -> LoadErrorKind {
        match self {
            Self::Read { .. } => LoadErrorKind::Unreadable,
            Self::Invalid(invalid) => match invalid.error {
                ScenarioError::Toml(_) => LoadErrorKind::TomlInvalid,
                ScenarioError::Invalid(_) => LoadErrorKind::Inconsistent,
            },
        }
    }
}

/// The kinds of [`LoadError`]; the text form is the label. Not its discriminants (ADR-216 item 1):
/// an invalid file is told apart by its inner error (not TOML, or values that do not fit), so the
/// crate-private `ScenarioError`'s two kinds are variants here and no label is written twice.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoadErrorKind {
    /// The file cannot be read.
    #[strum(to_string = "scenario-unreadable")]
    Unreadable,
    /// Not TOML, an unknown key, or a value of the wrong type or out of range.
    #[strum(to_string = "scenario-toml-invalid")]
    TomlInvalid,
    /// Values that do not fit together.
    #[strum(to_string = "scenario-invalid")]
    Inconsistent,
}

impl TextForm for LoadErrorKind {
    const WHAT: &'static str = "scenario load error";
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
    /// The scenario file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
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
                    self.line(f, problem.span(), &ErrorChain(problem))?;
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

/// The 1-based line and column (in characters) of byte `offset` of `text`.
pub(crate) fn line_column(text: &str, offset: usize) -> (usize, usize) {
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
mod tests;
