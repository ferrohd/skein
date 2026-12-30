// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! [`Label`]: the `kind()` of a type this crate does not name.

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A stable, low-cardinality label: the `kind()` of an outcome, an action or a reason of a daemon's
/// core (ADR-175 item 3, AGENTS.md *Decisions return outcomes with reasons*). A body carries it as
/// text because this crate does not depend on the cores (ADR-175 item 7), so it cannot name their
/// enums. It is what every `kind()` in the workspace is: words of lowercase ASCII letters and
/// digits joined by single `-` (`config-unreadable`), never a message.
///
/// The field is private, so a label is always one of these:
///
/// ```compile_fail,E0423
/// use skein_api::Label;
///
/// let label = Label(String::from("Not a label"));
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Label(String);

impl Label {
    /// The label `kind`, as a core's `kind()` gives it.
    ///
    /// # Errors
    /// [`LabelError`] if `kind` is not words of lowercase ASCII letters and digits joined by
    /// single `-`.
    pub fn new(kind: &str) -> Result<Self, LabelError> {
        Self::try_from(kind.to_owned())
    }

    /// The label's text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Label {
    type Error = LabelError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let is_word = |word: &str| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        };
        if text.split('-').all(is_word) {
            Ok(Self(text))
        } else {
            Err(LabelError(text))
        }
    }
}

impl From<Label> for String {
    fn from(label: Label) -> Self {
        label.0
    }
}

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A text that is not a [`Label`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("label {0:?} is not lowercase words joined by \"-\"")]
pub struct LabelError(String);

impl LabelError {
    /// Stable, low-cardinality label for logs, status and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        "label-invalid"
    }
}

#[cfg(test)]
mod tests;
