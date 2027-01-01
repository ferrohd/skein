// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The mesh passphrase (ADR-076 item 3, ADR-115): its file's path, its read into a buffer that is
//! wiped when dropped, its validation into a [`Passphrase`], and why a node has none
//! ([`PassphraseProblem`]). Only radiod, gossipd and the simulator read it (07 §6.3); it
//! depends on no other Skein crate (ADR-190 item 4).

use std::fmt;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use thiserror::Error;
use zeroize::{Zeroize as _, ZeroizeOnDrop, Zeroizing};

/// `/persist/skein/mesh-passphrase` (ADR-076).
pub const PASSPHRASE_PATH: &str = "/persist/skein/mesh-passphrase";

/// Shortest mesh passphrase in characters (ADR-076).
const PASSPHRASE_MIN_CHARS: usize = 8;
/// Longest mesh passphrase in characters (ADR-076).
const PASSPHRASE_MAX_CHARS: usize = 63;
/// Longest passphrase file: the longest passphrase and the `\r\n`
/// [`Passphrase::from_file_content`] strips (ADR-076, ADR-077).
const MAX_FILE_BYTES: usize = PASSPHRASE_MAX_CHARS + 2;
/// How much of a passphrase file [`read`] reads: one byte more than [`MAX_FILE_BYTES`], so a
/// content that fills it shows that the file is longer than any passphrase file, without the rest
/// being read (ADR-224).
const READ_BOUND: usize = MAX_FILE_BYTES + 1;

/// Why the passphrase file content is not a passphrase. Never contains the content itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PassphraseError {
    /// Not 8–63 characters long, counted: the content is at most 65 bytes, the longest passphrase
    /// file (else [`Self::TooLong`]).
    #[error("passphrase must be {PASSPHRASE_MIN_CHARS}–{PASSPHRASE_MAX_CHARS} characters, has {0}")]
    WrongLength(usize),
    /// Longer than any passphrase file, 63 characters and a trailing `\r\n`: refused on its length
    /// alone, uncounted, as [`read`] reads no further than one byte past it (ADR-224).
    #[error(
        "passphrase must be {PASSPHRASE_MIN_CHARS}–{PASSPHRASE_MAX_CHARS} characters, has more \
         than {PASSPHRASE_MAX_CHARS}"
    )]
    TooLong,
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
/// copied::<skein_passphrase::Passphrase>();
/// ```
pub struct Passphrase(String);

impl Passphrase {
    /// Reads the content of `/persist/skein/mesh-passphrase`. Exactly one trailing `\n` or `\r\n`
    /// is removed, so files written with `echo` work; everything else counts (ADR-077). A content
    /// longer than any passphrase file is refused before its bytes are looked at, as a [`read`]
    /// that stops at its bound gives. The caller wipes `content` (ADR-115).
    ///
    /// # Errors
    /// [`PassphraseError::TooLong`] past the longest passphrase file, else [`PassphraseError`] if
    /// the rest is not 8–63 printable ASCII characters.
    pub fn from_file_content(content: &[u8]) -> Result<Self, PassphraseError> {
        if content.len() > MAX_FILE_BYTES {
            return Err(PassphraseError::TooLong);
        }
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

/// The content of a passphrase file as [`read`] read it: the whole file, or, when it is longer
/// than any passphrase file (63 characters and `\r\n`), as much of it as one byte past that, which
/// [`Passphrase::from_file_content`] refuses as [`PassphraseError::TooLong`] (ADR-224). It has no
/// `Display`, its `Debug` is redacted, and it is not `Clone`.
///
/// Its buffer has its full size before the read fills it, so it never grows, and `Zeroizing` wipes
/// it in place when the content is dropped (ADR-115, ADR-224). It sits on the heap, so moving the
/// content copies a pointer, not the bytes (ADR-115 item 4).
///
/// ```compile_fail,E0277
/// fn copied<T: Clone>() {}
/// copied::<skein_passphrase::FileContent>();
/// ```
pub struct FileContent {
    /// Zeroed and full-size before the read fills it; wiped in place when dropped. `Zeroizing`
    /// inside the `Box`: zeroize wipes an array, and no `Box` of one.
    bytes: Box<Zeroizing<[u8; READ_BOUND]>>,
    /// How many of `bytes` the read filled: at most [`READ_BOUND`].
    len: usize,
}

impl FileContent {
    /// The content read from `source`: until its end, or until [`READ_BOUND`] bytes, whichever
    /// comes first. Nothing past the bound is read.
    fn read_from(mut source: impl Read) -> io::Result<Self> {
        // Filled in place, so a read that fails halfway is wiped too.
        let mut content = Self {
            bytes: Box::new(Zeroizing::new([0; READ_BOUND])),
            len: 0,
        };
        while let Some(rest @ [_, ..]) = content.bytes.get_mut(content.len..) {
            match source.read(rest) {
                Ok(0) => break,
                // A reader that claims more than it was given (against `Read`'s contract) fills the
                // buffer, and no more.
                Ok(n) => content.len = content.len.saturating_add(n).min(READ_BOUND),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(content)
    }

    /// The bytes read, for [`Passphrase::from_file_content`].
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl ZeroizeOnDrop for FileContent {}

impl fmt::Debug for FileContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FileContent({Redacted:?})")
    }
}

/// Reads the passphrase file at `path` ([`PASSPHRASE_PATH`] on a node): `None` if there is none, as
/// on a fresh node ([`PassphraseProblem::NoFile`]). [`Passphrase::from_file_content`] makes the
/// passphrase of the content. A file longer than any passphrase file is read no further than one
/// byte past that, so a corrupt or huge file costs no more memory than a passphrase
/// ([`FileContent`]).
///
/// # Errors
/// The [`io::Error`] of any other failure to open or read the file.
pub fn read(path: &Path) -> io::Result<Option<FileContent>> {
    match File::open(path) {
        Ok(file) => FileContent::read_from(file).map(Some),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests;
