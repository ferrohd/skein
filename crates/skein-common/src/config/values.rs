// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Validated values of the node configuration (07 §9, ADR-076, ADR-077); the node ID lives in
//! [`crate::identity`].

use std::fmt;

use serde::Deserialize;
use thiserror::Error;

/// Longest callsign in bytes (ADR-076).
const CALLSIGN_MAX_BYTES: usize = 32;
/// Prefix of the mesh ID on both bands (04 §4).
const MESH_ID_PREFIX: &str = "skein-";
/// Longest 802.11 mesh ID in bytes (IEEE 802.11-2020 Mesh ID element: 0–32 octets).
const MESH_ID_MAX_BYTES: usize = 32;
/// Longest mesh name: what is left of the mesh ID after the prefix (ADR-076: 26 bytes).
const MESH_NAME_MAX_BYTES: usize = MESH_ID_MAX_BYTES - MESH_ID_PREFIX.len();
/// Shortest mesh passphrase in characters (ADR-076).
const PASSPHRASE_MIN_CHARS: usize = 8;
/// Longest mesh passphrase in characters (ADR-076).
const PASSPHRASE_MAX_CHARS: usize = 63;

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
fn check_text(text: &str, max_bytes: usize) -> Result<(), TextError> {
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

/// The node's callsign: free text, 1–32 bytes of UTF-8 without control characters (ADR-076
/// item 6). Unset → CoT uses `skein-N` (B5). Compared byte for byte like a [`MeshName`]: not
/// normalised, and format characters (category Cf, e.g. U+200B) are accepted.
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

/// The mesh name: 1–26 bytes of UTF-8 without control characters, case-sensitive (ADR-076
/// item 6). Compared byte for byte, without Unicode normalisation: the NFC and NFD forms of one
/// name ("é" as U+00E9 or as "e" + U+0301) are different mesh IDs, each with its own
/// `chan-seq-v1` order, so their nodes never mesh. Only control characters (category Cc) are
/// refused: format characters (Cf, e.g. U+200B) are accepted.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct MeshName(String);

impl MeshName {
    /// The name text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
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
    /// The mesh ID text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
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

/// Why the passphrase file content is not a passphrase. Never contains the content itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PassphraseError {
    /// Not 8–63 characters long.
    #[error("passphrase must be {PASSPHRASE_MIN_CHARS}–{PASSPHRASE_MAX_CHARS} characters, has {0}")]
    WrongLength(usize),
    /// Contains a byte outside printable ASCII (0x20–0x7E).
    #[error("passphrase must be printable ASCII")]
    NotPrintableAscii,
}

/// The mesh SAE passphrase, also the source of the gossip HMAC key (ADR-060): 8–63 printable
/// ASCII characters (ADR-076). It has no `Display` or `Serialize`, and `Debug` is redacted.
#[derive(Clone)]
pub struct Passphrase(String);

impl Passphrase {
    /// Reads the content of `/persist/skein/mesh-passphrase`. Exactly one trailing `\n` or `\r\n`
    /// is removed, so files written with `echo` work; everything else counts (ADR-077).
    ///
    /// # Errors
    /// [`PassphraseError`] if the rest is not 8–63 printable ASCII characters.
    pub fn from_file_content(content: &[u8]) -> Result<Self, PassphraseError> {
        let content = content
            .strip_suffix(b"\r\n")
            .or_else(|| content.strip_suffix(b"\n"))
            .unwrap_or(content);
        if !content.iter().all(|&b| (0x20..=0x7e).contains(&b)) {
            return Err(PassphraseError::NotPrintableAscii);
        }
        if !(PASSPHRASE_MIN_CHARS..=PASSPHRASE_MAX_CHARS).contains(&content.len()) {
            return Err(PassphraseError::WrongLength(content.len()));
        }
        // Printable ASCII is valid UTF-8.
        #[expect(
            clippy::map_err_ignore,
            reason = "the UTF-8 error would carry the secret's bytes; the check above rules it out"
        )]
        let secret =
            String::from_utf8(content.to_vec()).map_err(|_| PassphraseError::NotPrintableAscii)?;
        Ok(Self(secret))
    }

    /// The secret, for the `wpa_supplicant` configuration, the gossip key derivation and the
    /// simulator's passphrase files (ADR-098) only.
    #[must_use]
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Passphrase({Redacted:?})")
    }
}

/// What `Debug` shows in place of a secret.
pub(super) struct Redacted;

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mesh_name_limit_leaves_room_for_the_prefix() {
        let longest = "a".repeat(26);
        let name = MeshName::try_from(longest).expect("26 bytes is allowed");
        assert_eq!(name.mesh_id().as_bytes().len(), 32);
        assert!(MeshName::try_from("a".repeat(27)).is_err());
        // Multi-byte UTF-8 counts in bytes: 13 × "é" (2 bytes each) = 26 bytes.
        assert!(MeshName::try_from("é".repeat(13)).is_ok());
        assert!(MeshName::try_from("é".repeat(14)).is_err());
    }

    #[test]
    fn free_text_rules_apply_to_callsigns_and_mesh_names() {
        for (text, expected) in [
            ("", Err(TextError::Empty)),
            ("IU0XYZ", Ok(())),
            ("Alpha 1", Ok(())),
            ("zero\u{200B}width", Ok(())),
            ("tab\there", Err(TextError::ControlCharacter)),
            ("line\nbreak", Err(TextError::ControlCharacter)),
        ] {
            assert_eq!(
                Callsign::try_from(text.to_owned()).map(|_| ()),
                expected,
                "callsign {text:?}"
            );
            assert_eq!(
                MeshName::try_from(text.to_owned()).map(|_| ()),
                expected,
                "mesh name {text:?}"
            );
        }
        assert_eq!(
            Callsign::try_from("x".repeat(33)).map(|_| ()),
            Err(TextError::TooLong { bytes: 33, max: 32 })
        );
    }

    #[test]
    fn the_nfc_and_nfd_forms_of_one_name_are_different_meshes() {
        let nfc = MeshName::try_from("caf\u{E9}".to_owned()).expect("NFC is accepted");
        let nfd = MeshName::try_from("cafe\u{301}".to_owned()).expect("NFD is accepted");
        assert_ne!(nfc.mesh_id(), nfd.mesh_id());
    }

    #[test]
    fn passphrase_file_loses_exactly_one_trailing_newline() {
        let read = |content: &[u8]| {
            Passphrase::from_file_content(content).map(|p| p.expose_secret().to_owned())
        };
        assert_eq!(read(b"correct horse"), Ok("correct horse".to_owned()));
        assert_eq!(read(b"correct horse\n"), Ok("correct horse".to_owned()));
        assert_eq!(read(b"correct horse\r\n"), Ok("correct horse".to_owned()));
        assert_eq!(read(b" spaced  "), Ok(" spaced  ".to_owned()));
        assert_eq!(
            read(b"correct horse\n\n"),
            Err(PassphraseError::NotPrintableAscii)
        );
        assert_eq!(read(b"short"), Err(PassphraseError::WrongLength(5)));
        assert_eq!(read(&[b'a'; 64]), Err(PassphraseError::WrongLength(64)));
        assert_eq!(
            read("pässphrase".as_bytes()),
            Err(PassphraseError::NotPrintableAscii)
        );
    }

    #[test]
    fn passphrase_debug_output_hides_the_secret() {
        let p = Passphrase::from_file_content(b"correct horse").expect("valid");
        assert_eq!(format!("{p:?}"), "Passphrase(<redacted>)");
    }
}
