// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The operator's `node.toml` as the node's parser reads it (07 §9), before the checks that need
//! the image.

use std::ops::Range;

use skein_common::radio::Mounting;
use thiserror::Error;
use toml::Table;

use super::SettingsErrorKind;
use super::files::{NodeFile, Section, ServiceSections};

/// A `node.toml` that the node's parser accepts: known sections and keys, values of the right type
/// and in range (07 §9). The check needs no image, so a tool that writes `node.toml` files (the
/// simulator, ADR-090) can hold one of these for each file it writes. The A-checks need the image's
/// defaults and profiles: the validator runs them.
#[derive(Debug, Clone)]
pub struct NodeToml {
    text: String,
    mounting: Option<Mounting>,
    sections: ServiceSections,
}

impl NodeToml {
    /// Checks `text` with the parser [`parse`](super::parse) and [`load`](super::load) use for
    /// `node.toml`.
    ///
    /// # Errors
    /// [`NodeTomlError`] when `text` is not a valid `node.toml`; [`parse`](super::parse) would
    /// find it unreadable, and the validator keep both bands down.
    pub fn parse(text: String) -> Result<Self, NodeTomlError> {
        let mut file = NodeFile::parse(&text).map_err(NodeTomlError)?;
        Ok(Self {
            text,
            mounting: file.mounting(),
            sections: file.sections(),
        })
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// `[node] mounting`, if the file sets it.
    #[must_use]
    pub const fn mounting(&self) -> Option<Mounting> {
        self.mounting
    }

    /// A service section as the file has it, if it has one; typed by the service that owns it.
    #[must_use]
    pub const fn section(&self, section: Section) -> Option<&Table> {
        self.sections.get(section)
    }
}

/// Two files are equal when their texts are: everything else is parsed from the text.
impl PartialEq for NodeToml {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for NodeToml {}

/// A text that is not a valid `node.toml`: what [`NodeToml::parse`] refuses, and the node's own
/// reading of the file ([`SettingsError::Node`](super::SettingsError::Node)).
#[derive(Debug, Error)]
#[error("node.toml is not valid")]
pub struct NodeTomlError(#[source] pub(super) toml::de::Error);

impl NodeTomlError {
    /// Its kind, whose text form is its label in logs, status and metrics (ADR-216): the node
    /// settings' [`SettingsErrorKind::Node`], the kind of the [`SettingsError`](super::SettingsError)
    /// it becomes.
    #[must_use]
    pub const fn kind(&self) -> SettingsErrorKind {
        SettingsErrorKind::Node
    }

    /// What is wrong, without its position: for a caller that reports it at its own source.
    #[must_use]
    pub fn message(&self) -> &str {
        self.0.message()
    }

    /// Where in the text, as a byte range, when the parser knows.
    #[must_use]
    pub fn span(&self) -> Option<Range<usize>> {
        self.0.span()
    }
}

#[cfg(test)]
mod tests;
