// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Validated values of the node configuration (07 §9, ADR-076, ADR-077); the node ID and the mesh
//! name live in [`crate::identity`].

use std::fmt;

use serde::Deserialize;
use thiserror::Error;

use crate::identity::{TextError, check_text};

/// Longest callsign in bytes (ADR-076).
const CALLSIGN_MAX_BYTES: usize = 32;
/// Shortest mesh passphrase in characters (ADR-076).
const PASSPHRASE_MIN_CHARS: usize = 8;
/// Longest mesh passphrase in characters (ADR-076).
const PASSPHRASE_MAX_CHARS: usize = 63;

/// The node's callsign: free text, 1–32 bytes of UTF-8 without control characters (ADR-076
/// item 6). Unset → CoT uses `skein-N` (B5). Compared byte for byte like a [`MeshName`]: not
/// normalised, and format characters (category Cf, e.g. U+200B) are accepted.
///
/// [`MeshName`]: crate::identity::MeshName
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
    use crate::identity::MeshName;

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
