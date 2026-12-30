// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Validated values of the node configuration (07 §9, ADR-076, ADR-077); the node ID and the mesh
//! name live in [`crate::identity`].

use std::fmt;

use serde::Deserialize;
use thiserror::Error;
use zeroize::{Zeroize as _, ZeroizeOnDrop};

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
///
/// Its text is wiped when it is dropped, and it is not `Clone`, so no copy outlives it unwiped:
/// code that needs it again borrows it, or shares it in an `Arc` (ADR-115).
///
/// ```compile_fail,E0277
/// fn copied<T: Clone>() {}
/// copied::<skein_common::config::Passphrase>();
/// ```
pub struct Passphrase(String);

impl Passphrase {
    /// Reads the content of `/persist/skein/mesh-passphrase`. Exactly one trailing `\n` or `\r\n`
    /// is removed, so files written with `echo` work; everything else counts (ADR-077). The
    /// caller wipes `content` (ADR-115).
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
        // A printable ASCII byte is a one-byte character, so the text fills the capacity it starts
        // with and never moves: a buffer that grows leaves its old copy behind, unwiped.
        let mut secret = String::with_capacity(content.len());
        secret.extend(content.iter().copied().map(char::from));
        Ok(Self(secret))
    }

    /// The secret, for the `wpa_supplicant` configuration, the gossip key derivation and the
    /// simulator's passphrase files (ADR-098) only.
    #[must_use]
    pub fn expose_secret(&self) -> &str {
        &self.0
    }

    /// Whether `other` is the same passphrase, for `skein-radio-core`'s comparison of the plan a
    /// band runs with and the plan it should run (ADR-115's follow-up, S3.01j): no read-back
    /// shows the passphrase a band joined with. A named method, not `PartialEq`, so no derive or
    /// `==` on a type that holds one compares secrets unseen. Its time depends on the texts, as
    /// `==` on strings does: both are passphrases the node held, the one a band started with and
    /// the one it read since, and whoever wrote the newer one (ADR-182) knows it already.
    #[must_use]
    pub fn is_same_as(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    /// Overwrites the text with zeros, its spare capacity too, and empties it.
    fn wipe(&mut self) {
        self.0.zeroize();
    }
}

impl Drop for Passphrase {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl ZeroizeOnDrop for Passphrase {}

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
    use rstest::rstest;

    use super::*;
    use crate::identity::MeshName;

    #[rstest]
    #[case::empty("", Err(TextError::Empty))]
    #[case::a_callsign("IU0XYZ", Ok(()))]
    #[case::two_words("Alpha 1", Ok(()))]
    #[case::a_zero_width_space("zero\u{200B}width", Ok(()))]
    #[case::a_tab("tab\there", Err(TextError::ControlCharacter))]
    #[case::a_line_break("line\nbreak", Err(TextError::ControlCharacter))]
    fn free_text_rules_apply_to_callsigns_and_mesh_names(
        #[case] text: &str,
        #[case] expected: Result<(), TextError>,
    ) {
        assert_eq!(
            Callsign::try_from(text.to_owned()).map(|_| ()),
            expected,
            "callsign"
        );
        assert_eq!(
            MeshName::try_from(text.to_owned()).map(|_| ()),
            expected,
            "mesh name"
        );
    }

    #[test]
    fn a_callsign_is_at_most_32_bytes() {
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

    #[rstest]
    #[case::the_same_text(b"correct horse", b"correct horse\n", true)]
    #[case::another_text(b"correct horse", b"correct mouse", false)]
    #[case::a_longer_text(b"correct horse", b"correct horses", false)]
    #[case::a_different_case(b"correct horse", b"Correct horse", false)]
    fn passphrases_are_the_same_when_their_texts_are(
        #[case] a: &[u8],
        #[case] b: &[u8],
        #[case] same: bool,
    ) {
        let read = |content| Passphrase::from_file_content(content).expect("valid");
        let (a, b) = (read(a), read(b));
        assert_eq!((a.is_same_as(&b), b.is_same_as(&a)), (same, same));
        assert!(a.is_same_as(&a));
    }

    #[test]
    fn a_passphrase_is_wiped_as_it_is_dropped() {
        let mut p = Passphrase::from_file_content(b"correct horse\n").expect("valid");
        assert_eq!(
            p.0.capacity(),
            "correct horse".len(),
            "filled without growing"
        );
        p.wipe();
        assert_eq!(p.expose_secret(), "");
    }

    /// A passphrase is never copied: it is not `Clone`. This does not compile if it is: both
    /// impls would apply.
    const _: () = {
        trait AmbiguousIfClone<A> {
            const NEVER_COPIED: () = ();
        }
        impl<T> AmbiguousIfClone<()> for T {}
        impl<T: Clone> AmbiguousIfClone<u8> for T {}
        let () = <Passphrase as AmbiguousIfClone<_>>::NEVER_COPIED;
    };
}
