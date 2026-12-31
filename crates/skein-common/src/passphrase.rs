// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The mesh passphrase (ADR-076 item 3, ADR-115): its file's path, its read into a buffer that is
//! wiped when dropped, its validation into a [`Passphrase`], and why a node has none
//! ([`PassphraseProblem`]). Only radiod, gossipd and the simulator read it (ADR-190 item 9). It
//! names nothing else of this crate, so it moves into a crate of its own (ADR-190 item 4).

use std::fmt;
use std::io;
use std::path::Path;

use thiserror::Error;
use zeroize::{Zeroize as _, ZeroizeOnDrop, Zeroizing};

/// `/persist/skein/mesh-passphrase` (ADR-076).
pub const PASSPHRASE_PATH: &str = "/persist/skein/mesh-passphrase";

/// Shortest mesh passphrase in characters (ADR-076).
const PASSPHRASE_MIN_CHARS: usize = 8;
/// Longest mesh passphrase in characters (ADR-076).
const PASSPHRASE_MAX_CHARS: usize = 63;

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
/// copied::<skein_common::passphrase::Passphrase>();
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
pub struct Redacted;

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// Why the passphrase cannot be used (ADR-076).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassphraseProblem {
    /// `/persist/skein/mesh-passphrase` does not exist.
    NoFile,
    /// The file exists but is not a valid passphrase.
    Invalid(PassphraseError),
}

/// Reads the passphrase file at `path` ([`PASSPHRASE_PATH`] on a node): `None` if there is none, as
/// on a fresh node ([`PassphraseProblem::NoFile`]). [`Passphrase::from_file_content`] makes the
/// passphrase of the content. The content is wiped when dropped (ADR-115): `fs::read` sizes the
/// buffer from the file's length, so it never grows, which would leave a copy behind.
///
/// # Errors
/// The [`io::Error`] of any other failure to read the file.
pub fn read(path: &Path) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(Zeroizing::new(bytes))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
