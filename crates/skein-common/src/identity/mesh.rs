// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The mesh's identity (04 §4, ADR-076): the mesh name set at provisioning and the mesh ID
//! `skein-<name>` on both bands, the input of `chan-seq-v1` and the gossip HMAC salt. The mesh
//! name's free-text rule is the callsign's too.

use std::fmt;

use serde::Deserialize;
use thiserror::Error;

/// Prefix of the mesh ID on both bands (04 §4).
const MESH_ID_PREFIX: &str = "skein-";
/// Longest 802.11 mesh ID in bytes (IEEE 802.11-2020 Mesh ID element: 0–32 octets).
const MESH_ID_MAX_BYTES: usize = 32;
/// Longest mesh name: what is left of the mesh ID after the prefix (ADR-076: 26 bytes).
const MESH_NAME_MAX_BYTES: usize = MESH_ID_MAX_BYTES - MESH_ID_PREFIX.len();

/// Free text that is not acceptable as a callsign or mesh name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum TextError {
    /// The text is empty.
    #[error("must not be empty")]
    Empty,
    /// The text is longer than allowed.
    #[error("is {bytes} bytes long, at most {max} allowed")]
    TooLong {
        /// Length of the text in bytes.
        bytes: usize,
        /// Largest allowed length in bytes.
        max: usize,
    },
    /// The text contains a control character.
    #[error("must not contain control characters")]
    ControlCharacter,
}

/// Checks free text: 1–`max_bytes` bytes of UTF-8 without control characters (ADR-076).
pub(crate) fn check_text(text: &str, max_bytes: usize) -> Result<(), TextError> {
    if text.is_empty() {
        Err(TextError::Empty)
    } else if text.len() > max_bytes {
        Err(TextError::TooLong {
            bytes: text.len(),
            max: max_bytes,
        })
    } else if text.chars().any(char::is_control) {
        Err(TextError::ControlCharacter)
    } else {
        Ok(())
    }
}

/// The mesh name: 1–26 bytes of UTF-8 without control characters, case-sensitive (ADR-076
/// item 6). Compared byte for byte, without Unicode normalisation: the NFC and NFD forms of one
/// name ("é" as U+00E9 or as "e" + U+0301) are different mesh IDs, each with its own
/// `chan-seq-v1` order, so their nodes never mesh. Only control characters (category Cc) are
/// refused: format characters (Cf, e.g. U+200B) are accepted.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct MeshName(String);

impl MeshName {
    crate::getters! {
        /// The name text.
        pub fn as_str(&self) -> &str = &self.0;
    }

    /// The mesh ID `skein-<name>` used on both bands.
    #[must_use]
    pub fn mesh_id(&self) -> MeshId {
        MeshId(format!("{MESH_ID_PREFIX}{}", self.0))
    }
}

impl TryFrom<String> for MeshName {
    type Error = TextError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        check_text(&text, MESH_NAME_MAX_BYTES).map(|()| Self(text))
    }
}

impl fmt::Display for MeshName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The mesh ID `skein-<name>` on both bands (04 §4): at most 32 bytes, also the input of the
/// `chan-seq-v1` hash and the gossip HMAC salt.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MeshId(String);

impl MeshId {
    crate::getters! {
        /// The mesh ID text.
        pub fn as_str(&self) -> &str = &self.0;
    }

    /// The mesh ID bytes (written hex-encoded into the `wpa_supplicant` configuration, ADR-076).
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl fmt::Display for MeshId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
