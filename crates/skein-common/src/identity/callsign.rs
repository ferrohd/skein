// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The node's callsign (ADR-076 item 6), free text under the mesh name's rule.

use std::fmt;

use serde::Deserialize;

use super::mesh::{TextError, check_text};

/// Longest callsign in bytes (ADR-076).
const CALLSIGN_MAX_BYTES: usize = 32;

/// The node's callsign: free text, 1–32 bytes of UTF-8 without control characters (ADR-076
/// item 6). Unset → CoT uses `skein-N` (B5). Compared byte for byte like a [`MeshName`]: not
/// normalised, and format characters (category Cf, e.g. U+200B) are accepted.
///
/// [`MeshName`]: super::MeshName
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Callsign(String);

impl Callsign {
    /// The callsign text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for Callsign {
    type Error = TextError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        check_text(&text, CALLSIGN_MAX_BYTES).map(|()| Self(text))
    }
}

impl fmt::Display for Callsign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
