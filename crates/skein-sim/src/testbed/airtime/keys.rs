// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Each radio's CCMP keys (ADR-113), as mac80211 holds them, and the frames they open.
//!
//! mac80211's debugfs lists a radio's keys under `ieee80211/<wiphy>/keys/<n>/` (`debugfs_key.c`):
//! `algorithm`, `keyidx` and `key`, and a `station` link to the peer of a station's key. A
//! radio's own keys open its frames:
//! - to one station, the key of that station with the frame's Key ID: the pairwise key (MTK);
//! - to a group, the key of no station with the frame's Key ID: the radio's group key (MGTK).
//!
//! A peer's group key is a station's key too, with another ID. simhost's kernel has no
//! `conf_flags` to tell pairwise keys, so when keys share a peer and an ID, each is tried, and the
//! plaintext's check picks one ([`payload::parse`]).
//!
//! The keys are read the first time a radio's frame needs them, and again when none opens a frame:
//! a new peering's keys are there before its first frame. A radio's keys are read at most every
//! [`REREAD_AFTER`].

use std::collections::HashMap;
use std::fs::{self, File};
use std::future::Future;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use skein_common::identity::{MacAddress, MacParseError};
use thiserror::Error;
use tokio::time::Instant;
use zeroize::Zeroizing;

use super::ccmp::{self, KeyId, Nonce, NotAKey, TemporalKey};
use super::frame::{Body, DataFrame};
use super::payload::{self, Payload};
use crate::testbed::plan::Radio;

/// CCMP-128's cipher suite as debugfs's `algorithm` writes it: OUI 00-0f-ac, type 4 (Table 9-180).
const CCMP_128: &str = "00-0f-ac:4";
/// The text of a CCMP-128 key as debugfs's `key` writes it: two hex digits for each of its 16
/// bytes, then a newline (`key_key_read`).
const KEY_TEXT_BYTES: usize = 33;
/// How soon a radio's keys are read again when none of them opens one of its frames: soon enough
/// for a new peering's first frames, seldom enough that a radio without keys costs little.
pub(crate) const REREAD_AFTER: Duration = Duration::from_millis(100);

/// A radio's CCMP-128 key. Cloned and compared in tests only, as its [`TemporalKey`].
#[derive(Debug)]
#[cfg_attr(test, derive(Clone, PartialEq, Eq))]
pub(crate) struct InstalledKey {
    /// Its ID.
    pub(crate) id: KeyId,
    /// The peer of a station's key; `None` for the radio's own group key.
    pub(crate) peer: Option<MacAddress>,
    /// The key.
    pub(crate) key: TemporalKey,
}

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
    Task(#[source] tokio::task::JoinError),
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
        tokio::task::spawn_blocking(move || read_keys(&dir))
            .await
            .map_err(KeysError::Task)?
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
    let peer = match fs::read_link(&link) {
        Ok(target) => Some(
            target
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .parse()
                .map_err(|source| KeysError::Station { path: link, source })?,
        ),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(source) => return Err(KeysError::Read { path: link, source }),
    };
    Ok(Some(InstalledKey { id, peer, key }))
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

/// A protected frame that no key opens.
#[derive(Debug, Error)]
pub(crate) enum Unopened {
    /// Its transmitter is no node's radio.
    #[error("{0} is no node's radio")]
    NoRadio(MacAddress),
    /// Its transmitter has no key for it.
    #[error("{radio} has no key {id:?} for {receiver}")]
    NoKey {
        /// The transmitter.
        radio: Radio,
        /// The frame's receiver.
        receiver: MacAddress,
        /// The frame's Key ID.
        id: KeyId,
    },
    /// No key of its transmitter gives it a plaintext.
    #[error("no key of {0} decrypts it")]
    Mismatch(Radio),
    /// Its transmitter's keys cannot be read.
    #[error("reading the keys")]
    Keys(#[from] KeysError),
}

impl Unopened {
    /// A stable label for logs.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NoRadio(_) => "key-no-radio",
            Self::NoKey { .. } => "key-missing",
            Self::Mismatch(_) => "key-mismatch",
            Self::Keys(e) => e.kind(),
        }
    }
}

/// The radios' keys as last read, and when.
#[derive(Debug)]
pub(crate) struct KeyRing<K> {
    port: K,
    radios: HashMap<Radio, Read>,
}

#[derive(Debug)]
struct Read {
    keys: Vec<InstalledKey>,
    at: Instant,
}

impl<K: InstalledKeys> KeyRing<K> {
    /// None read yet, from `port`.
    #[must_use]
    pub(crate) fn new(port: K) -> Self {
        Self {
            port,
            radios: HashMap::new(),
        }
    }

    /// What `frame` carries, at `now`: a frame in the clear as it is, a protected one decrypted
    /// with its transmitter's keys.
    ///
    /// # Errors
    /// [`Unopened`] for a protected frame no key of its transmitter opens.
    pub(crate) async fn open(
        &mut self,
        frame: &DataFrame<'_>,
        now: Instant,
    ) -> Result<Payload, Unopened> {
        let (ccmp, ciphertext) = match frame.body {
            // Not a mesh frame's start: nothing batman-adv sent.
            Body::Clear(plain) => {
                return Ok(payload::parse(plain, frame.msdus, frame.mesh).unwrap_or(Payload::Other));
            }
            Body::Protected { ccmp, ciphertext } => (ccmp, ciphertext),
        };
        let radio = radio_of(frame.transmitter).ok_or(Unopened::NoRadio(frame.transmitter))?;
        let read_now = !self.radios.contains_key(&radio);
        if read_now {
            self.read(radio, now).await?;
        }
        let nonce = Nonce {
            priority: frame.priority,
            transmitter: frame.transmitter,
            pn: ccmp.pn,
        };
        match self.try_keys(radio, frame, ccmp.key_id, nonce, ciphertext) {
            Ok(payload) => Ok(payload),
            Err(unopened) if read_now || !self.may_reread(radio, now) => Err(unopened),
            Err(_) => {
                self.read(radio, now).await?;
                self.try_keys(radio, frame, ccmp.key_id, nonce, ciphertext)
            }
        }
    }

    /// Reads `radio`'s keys.
    async fn read(&mut self, radio: Radio, now: Instant) -> Result<(), KeysError> {
        let keys = self.port.keys(radio).await;
        // A failed read waits as long as a good one.
        let read = self.radios.entry(radio).or_insert(Read {
            keys: Vec::new(),
            at: now,
        });
        read.at = now;
        read.keys = keys?;
        Ok(())
    }

    fn may_reread(&self, radio: Radio, now: Instant) -> bool {
        self.radios
            .get(&radio)
            .is_none_or(|read| now.saturating_duration_since(read.at) >= REREAD_AFTER)
    }

    /// The payload of `frame` under the first of `radio`'s keys for it that gives a plaintext.
    fn try_keys(
        &self,
        radio: Radio,
        frame: &DataFrame<'_>,
        id: KeyId,
        nonce: Nonce,
        ciphertext: &[u8],
    ) -> Result<Payload, Unopened> {
        let peer = (!frame.receiver.is_multicast()).then_some(frame.receiver);
        let mut candidates = self
            .radios
            .get(&radio)
            .map_or(&[][..], |read| read.keys.as_slice())
            .iter()
            .filter(|key| key.id == id && key.peer == peer)
            .peekable();
        if candidates.peek().is_none() {
            return Err(Unopened::NoKey {
                radio,
                receiver: frame.receiver,
                id,
            });
        }
        candidates
            .find_map(|key| {
                let plain = ccmp::decrypt(&key.key, nonce, ciphertext);
                payload::parse(&plain, frame.msdus, frame.mesh).ok()
            })
            .ok_or(Unopened::Mismatch(radio))
    }
}

/// The radio whose permanent address is `address` (04 §9, ADR-093).
fn radio_of(address: MacAddress) -> Option<Radio> {
    let (node, role) = address.decode()?;
    Some(Radio::new(node, role.band()?))
}

#[cfg(test)]
mod tests;
