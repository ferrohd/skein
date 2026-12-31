// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The radios' keys as mac80211's debugfs lists them (ADR-113): the port the airtime's loop reads a
//! radio's keys through when its [`KeyRing`](super::keys::KeyRing) asks for them.
//!
//! mac80211's debugfs lists a radio's keys under `ieee80211/<wiphy>/keys/<n>/` (`debugfs_key.c`):
//! `algorithm`, `keyidx` and `key`, and a `station` link to the peer of a station's key. A read
//! runs on the runtime's blocking pool (ADR-157).

use std::fs::{self, File};
use std::future::Future;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use skein_common::identity::MacParseError;
use thiserror::Error;
use zeroize::Zeroizing;

use super::ccmp::{KeyId, NotAKey, TemporalKey};
use super::keys::{Holder, InstalledKey};
use crate::fs::blocking;
use crate::testbed::plan::Radio;

/// CCMP-128's cipher suite as debugfs's `algorithm` writes it: OUI 00-0f-ac, type 4 (Table 9-180).
const CCMP_128: &str = "00-0f-ac:4";
/// The text of a CCMP-128 key as debugfs's `key` writes it: two hex digits for each of its 16
/// bytes, then a newline (`key_key_read`).
const KEY_TEXT_BYTES: usize = 33;

/// The radios' keys (ADR-113).
pub(crate) trait InstalledKeys {
    /// `radio`'s CCMP-128 keys, as they are now.
    fn keys(
        &self,
        radio: Radio,
    ) -> impl Future<Output = Result<Vec<InstalledKey>, KeysError>> + Send;
}

/// A radio's keys that cannot be read.
#[derive(Debug, Error)]
pub(crate) enum KeysError {
    /// A directory or file of debugfs that cannot be read.
    #[error("reading {}", path.display())]
    Read {
        /// The directory or file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A key's `key` file holds no key.
    #[error("{} holds no key", path.display())]
    Key {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: NotAKey,
    },
    /// A key's `keyidx` file holds no number.
    #[error("{} holds {text:?}, not a key ID", path.display())]
    Index {
        /// The file.
        path: PathBuf,
        /// What it holds.
        text: String,
    },
    /// A key's `station` link names no station.
    #[error("{} names no station", path.display())]
    Station {
        /// The link.
        path: PathBuf,
        /// Why.
        #[source]
        source: MacParseError,
    },
    /// The read stopped before it ended.
    #[error("reading the keys stopped")]
    Task(#[from] tokio::task::JoinError),
}

impl KeysError {
    /// A stable label for logs.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Read { .. } => "keys-read",
            Self::Key { .. } => "keys-key",
            Self::Index { .. } => "keys-index",
            Self::Station { .. } => "keys-station",
            Self::Task(_) => "keys-task",
        }
    }
}

/// The keys in mac80211's debugfs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DebugfsKeys {
    root: PathBuf,
}

impl DebugfsKeys {
    /// The keys in the debugfs mounted at `root`.
    #[must_use]
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
        }
    }
}

impl InstalledKeys for DebugfsKeys {
    async fn keys(&self, radio: Radio) -> Result<Vec<InstalledKey>, KeysError> {
        let dir = self
            .root
            .join("ieee80211")
            .join(radio.to_string())
            .join("keys");
        blocking(move || read_keys(&dir)).await
    }
}

/// The CCMP-128 keys in `dir`. A key removed while it is read is left out.
fn read_keys(dir: &Path) -> Result<Vec<InstalledKey>, KeysError> {
    let failed = |path: &Path| {
        let path = path.to_owned();
        move |source| KeysError::Read { path, source }
    };
    let mut keys = Vec::new();
    for entry in fs::read_dir(dir).map_err(failed(dir))? {
        let entry = entry.map_err(failed(dir))?;
        if let Some(key) = read_key(&entry.path())? {
            keys.push(key);
        }
    }
    Ok(keys)
}

/// The key in `dir`, if it is a CCMP-128 key still there.
fn read_key(dir: &Path) -> Result<Option<InstalledKey>, KeysError> {
    let mut algorithm = String::new();
    if read_text(dir, "algorithm", &mut algorithm)?.is_none() || algorithm.trim_end() != CCMP_128 {
        return Ok(None);
    }
    let mut index = String::new();
    // Wiped once parsed (ADR-115), and sized for the key's text, so the read never grows it,
    // which would leave a copy behind.
    let mut key = Zeroizing::new(String::with_capacity(KEY_TEXT_BYTES));
    let (Some(index_path), Some(key_path)) = (
        read_text(dir, "keyidx", &mut index)?,
        read_text(dir, "key", &mut key)?,
    ) else {
        return Ok(None);
    };
    let id = index
        .trim_end()
        .parse()
        .ok()
        .and_then(KeyId::new)
        .ok_or_else(|| KeysError::Index {
            path: index_path,
            text: index.trim_end().to_owned(),
        })?;
    let key = TemporalKey::from_hex(&key).map_err(|source| KeysError::Key {
        path: key_path,
        source,
    })?;
    let link = dir.join("station");
    let holder = match fs::read_link(&link) {
        Ok(target) => Holder::Station(
            target
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .parse()
                .map_err(|source| KeysError::Station { path: link, source })?,
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Holder::Group,
        Err(source) => return Err(KeysError::Read { path: link, source }),
    };
    Ok(Some(InstalledKey { id, holder, key }))
}

/// Reads the file `name` in `dir` into `text`; its path, or `None` if it is gone.
fn read_text(dir: &Path, name: &str, text: &mut String) -> Result<Option<PathBuf>, KeysError> {
    let path = dir.join(name);
    match File::open(&path).and_then(|mut file| file.read_to_string(text)) {
        Ok(_) => Ok(Some(path)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(KeysError::Read { path, source }),
    }
}

#[cfg(test)]
mod tests;
