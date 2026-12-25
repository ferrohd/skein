// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! skein-sim's file helpers, each once: a directory refused unless it is empty, a file made new, a
//! file replaced whole, a file or a directory removed if it is there, and the names a directory
//! holds; and [`blocking`], which runs blocking work off the runtime's threads.
//!
//! One I/O style: the helpers are blocking `std::fs` calls, and code on the runtime runs them, with
//! the rest of a step's file work, in one [`blocking`] call, not through `tokio::fs`. That is a
//! `spawn_blocking` per call, so a step of several calls would hop to the blocking pool once for
//! each, and its `File` writes in the background, so a write's error shows only at the next call.
//! The run's directory ([`output`](crate::output)) calls the helpers directly, as it does its other
//! file work.
//!
//! Their errors are `io::Error`s, or a step's with one: each caller names the file in its own error.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

use thiserror::Error;
use tokio::task::JoinError;
use tracing::Span;

/// The bits std makes a file with when it is given none, `rw-rw-rw-`, less the umask's
/// (`OpenOptionsExt::mode`).
const STD_MODE: u32 = 0o666;

/// The permission bits a file is made with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileMode {
    /// These, less the umask's, as `open(2)` makes a file; a file that is there keeps its own.
    Umasked(u32),
    /// These exactly, whatever the umask: set again once the file is open, a new one or one that
    /// is there.
    Exactly(u32),
}

impl FileMode {
    /// std's, which `File::create` and `fs::write` make a file with.
    pub(crate) const STD: Self = Self::Umasked(STD_MODE);

    /// `path` opened with `options` and these bits.
    fn open(self, options: &mut OpenOptions, path: &Path) -> io::Result<File> {
        match self {
            Self::Umasked(bits) => options.mode(bits).open(path),
            Self::Exactly(bits) => {
                let file = options.mode(bits).open(path)?;
                file.set_permissions(Permissions::from_mode(bits))?;
                Ok(file)
            }
        }
    }
}

/// How far a replaced file is written before it takes the old one's place ([`replace`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Durability {
    /// On the disk (`fsync(2)`) before it is renamed: a crash leaves the old file or the new one in
    /// full. The directory is not synced, so the rename itself may not survive a crash.
    Synced,
    /// Renamed once written, without waiting for the disk: a reader never sees part of it, but a
    /// crash may leave less than was written.
    Unsynced,
}

/// Refuses `dir` unless it holds nothing; one that does not exist holds nothing.
///
/// # Errors
/// [`Refused::NotEmpty`] if it holds anything; [`Refused::Unreadable`] if it cannot be read.
pub(crate) fn refuse_non_empty(dir: &Path) -> Result<(), Refused> {
    match fs::read_dir(dir) {
        Ok(mut entries) => match entries.next() {
            Some(_) => Err(Refused::NotEmpty),
            None => Ok(()),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Refused::Unreadable(e)),
    }
}

/// Why [`refuse_non_empty`] refused a directory; the caller names it.
#[derive(Debug, Error)]
pub(crate) enum Refused {
    /// It holds a file or a directory.
    #[error("the directory is not empty")]
    NotEmpty,
    /// It cannot be read.
    #[error("the directory cannot be read")]
    Unreadable(#[source] io::Error),
}

/// Makes the file `path`, which must not exist, with `mode`, and writes `bytes` into it.
///
/// # Errors
/// The error of the first step that fails: `AlreadyExists` if something is at `path`.
pub(crate) fn create_new_with(path: &Path, bytes: &[u8], mode: FileMode) -> io::Result<()> {
    let mut file = mode.open(OpenOptions::new().write(true).create_new(true), path)?;
    file.write_all(bytes)
}

/// Replaces the file `path` whole with one holding `bytes`: they are written at `staged`, with
/// `mode` (truncated if a file is there), as far as `durability` says, then `staged` is renamed
/// over `path`. A reader of `path` sees the old file or the new one, never part of one. When the
/// replace fails, what was written at `staged` stays: the caller removes it, or finds it later.
///
/// # Errors
/// [`ReplaceError::Stage`] if `staged` cannot be written; [`ReplaceError::Rename`] if it cannot take
/// the place of `path`.
pub(crate) fn replace(
    path: &Path,
    staged: &Path,
    bytes: &[u8],
    durability: Durability,
    mode: FileMode,
) -> Result<(), ReplaceError> {
    let stage = || {
        let mut file = mode.open(
            OpenOptions::new().write(true).create(true).truncate(true),
            staged,
        )?;
        file.write_all(bytes)?;
        match durability {
            Durability::Synced => file.sync_all(),
            Durability::Unsynced => Ok(()),
        }
    };
    stage().map_err(ReplaceError::Stage)?;
    fs::rename(staged, path).map_err(ReplaceError::Rename)
}

/// Why [`replace`] failed: the step, with its error; the caller names the files.
#[derive(Debug, Error)]
pub(crate) enum ReplaceError {
    /// The staged file cannot be written.
    #[error("cannot write the staged file")]
    Stage(#[source] io::Error),
    /// The staged file cannot be renamed over the file.
    #[error("cannot rename the staged file over the file")]
    Rename(#[source] io::Error),
}

impl ReplaceError {
    /// The step's error.
    pub(crate) fn into_source(self) -> io::Error {
        match self {
            Self::Stage(e) | Self::Rename(e) => e,
        }
    }
}

/// Removes the file `path`; whether it was there.
///
/// # Errors
/// The removal's error, unless nothing was there.
pub(crate) fn remove_if_there(path: &Path) -> io::Result<bool> {
    if_there(fs::remove_file(path))
}

/// Removes the directory `dir` with all it holds; whether it was there.
///
/// # Errors
/// The removal's error, unless nothing was there.
pub(crate) fn remove_all_if_there(dir: &Path) -> io::Result<bool> {
    if_there(fs::remove_dir_all(dir))
}

/// A removal's result, `removed`, with nothing to remove as `false`.
fn if_there(removed: io::Result<()>) -> io::Result<bool> {
    match removed {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// The names in `dir` that `parse` takes, parsed and sorted; none if `dir` does not exist. A name
/// that is not UTF-8 is none it takes.
///
/// # Errors
/// The error of reading `dir`.
pub(crate) fn list_names<T: Ord>(
    dir: &Path,
    mut parse: impl FnMut(&str) -> Option<T>,
) -> io::Result<Vec<T>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut names = Vec::new();
    for entry in entries {
        names.extend(entry?.file_name().to_str().and_then(&mut parse));
    }
    names.sort_unstable();
    Ok(names)
}

/// Runs `work`, which blocks, on the runtime's blocking pool, in the current span, so what it logs
/// names the step it is part of.
///
/// # Errors
/// `work`'s error, or its task's [`JoinError`] as an `E`: it panicked, or the runtime is shutting
/// down.
pub(crate) async fn blocking<T, E>(
    work: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> Result<T, E>
where
    T: Send + 'static,
    E: From<JoinError> + Send + 'static,
{
    let span = Span::current();
    tokio::task::spawn_blocking(move || span.in_scope(work)).await?
}

/// The mode of the file at `path`: its permission bits, with setuid, setgid and sticky, as the
/// tests compare them.
///
/// # Panics
/// If `path` has no metadata.
#[cfg(test)]
pub(crate) fn mode_of(path: &Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o7777
}

#[cfg(test)]
mod tests;
