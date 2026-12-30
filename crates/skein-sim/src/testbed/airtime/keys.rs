// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Each radio's CCMP keys (ADR-113), as mac80211 holds them, and the frames they open.
//!
//! A radio's own keys open its frames:
//! - to one station, the key of that station with the frame's Key ID: the pairwise key (MTK);
//! - to a group, the key of no station with the frame's Key ID: the radio's group key (MGTK).
//!
//! A peer's group key is a station's key too, with another ID. simhost's kernel has no
//! `conf_flags` to tell pairwise keys, so when keys share a peer and an ID, each is tried, and the
//! plaintext's check picks one ([`payload::parse`]).
//!
//! The ring reads no keys itself: for a frame that needs its transmitter's keys read, it asks for
//! the read ([`Opening::Read`]); the airtime's loop makes it through its port
//! ([`super::debugfs`]), hands the ring how it ended ([`KeyRing::answer`]) and opens the frame
//! again, which the read's marks then decide without another read. The keys are read the first
//! time a radio's frame needs them, and again when none opens a frame (ADR-165, ADR-169):
//! - at once, when the frame's key is missing and no read has missed it since it was last there: a
//!   new peering's keys are in debugfs before its first frame (`ieee80211_key_link` adds a key's
//!   directory before it returns, and `wpa_supplicant` installs the keys before the peer link is
//!   established, the first that mesh sends unicast data on), so one read finds them;
//! - at once, when keys are in the frame's slot but none opens it, and no read has been made for it
//!   since a frame of it last opened: a peering made again took the old key out and put a new one
//!   in since the last read (the kernel never replaces a key in place in a mesh: the old station
//!   and its keys go first), so one read finds the new one;
//! - otherwise at most every [`REREAD_AFTER`], and a failed read waits as long.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use skein_common::identity::MacAddress;
use thiserror::Error;

use super::ccmp::{self, KeyId, Nonce, TemporalKey};
use super::frame::{Body, DataFrame};
use super::payload::{self, Payload};
use crate::testbed::plan::Radio;

/// How soon a radio's keys are read again when none of them opens one of its frames, unless the
/// frame's key is one no read has missed yet (ADR-165) or its slot's keys may have been replaced
/// since the last read (ADR-169): seldom enough that a radio without keys costs little.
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
}

impl Unopened {
    /// A stable label for logs.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NoRadio(_) => "key-no-radio",
            Self::NoKey { .. } => "key-missing",
            Self::Mismatch(_) => "key-mismatch",
        }
    }
}

/// What a frame carries, why it stays closed, or the read of its transmitter's keys it needs
/// first.
#[derive(Debug)]
#[must_use = "a frame's payload, why it stays closed, or a read to make and answer"]
pub(crate) enum Opening {
    /// What it carries: a frame in the clear as it is, a protected one decrypted with its
    /// transmitter's keys.
    Opened(Payload),
    /// No key of its transmitter opens it, and none is read for it now.
    Closed(Unopened),
    /// Its transmitter's keys are read first: [`KeyRing::answer`] takes how the read ended, and
    /// the frame is opened again.
    Read(KeysRequest),
}

/// A request to read a radio's keys for a frame of one slot (ADR-165, ADR-169). Only the ring
/// makes one, and it is answered once.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "the ring learns of the read only from its answer"]
pub(crate) struct KeysRequest {
    radio: Radio,
    slot: Slot,
}

impl KeysRequest {
    /// The radio whose keys are read.
    #[must_use]
    pub(crate) const fn radio(&self) -> Radio {
        self.radio
    }
}

/// How the read of a radio's keys a ring asked for ended.
#[derive(Debug)]
pub(crate) enum Answer {
    /// With the radio's CCMP-128 keys, as they are now.
    Found(Vec<InstalledKey>),
    /// Without: the keys could not be read. Why stays with the reader; the ring waits as long as
    /// after a read that found keys.
    Failed,
}

/// The key a protected frame needs among its transmitter's: the key of its receiver, or of no
/// station for a frame to a group, with its Key ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Slot {
    peer: Option<MacAddress>,
    id: KeyId,
}

impl Slot {
    /// The slot of `frame`, whose Key ID is `id`.
    fn of(frame: &DataFrame<'_>, id: KeyId) -> Self {
        Self {
            peer: (!frame.receiver.is_multicast()).then_some(frame.receiver),
            id,
        }
    }

    /// Whether `key` is in this slot.
    fn holds(self, key: &InstalledKey) -> bool {
        key.id == self.id && key.peer == self.peer
    }
}

/// Why a frame its transmitter's keys as read did not open stayed closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Closed {
    /// No key in its slot.
    Missing,
    /// Keys in its slot, none of which gives it a plaintext.
    Mismatch,
}

impl Closed {
    /// As the frame's problem.
    const fn unopened(self, radio: Radio, frame: &DataFrame<'_>, slot: Slot) -> Unopened {
        match self {
            Self::Missing => Unopened::NoKey {
                radio,
                receiver: frame.receiver,
                id: slot.id,
            },
            Self::Mismatch => Unopened::Mismatch(radio),
        }
    }
}

/// Whether a radio's keys are read again for a frame they did not open, and why (ADR-165,
/// ADR-169).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reread {
    /// Read: the radio's keys were never read.
    First,
    /// Read now: the frame's key is missing, and no read has missed it since it was last there,
    /// so it may have come since the last read, as a new peering's key does.
    NewKey,
    /// Read now: keys are in the frame's slot but none opens it, and no read has been made for it
    /// since a frame of it last opened, so its key may have been replaced since the last read, as
    /// a peering made again replaces it.
    Replaced,
    /// Read: [`REREAD_AFTER`] has passed since the last read.
    Due,
    /// Not yet: the last read failed, and a failed read waits as long as a good one.
    Failed,
    /// Not yet: the frame's key is missing, and a read since it was last there missed it.
    Missed,
    /// Not yet: keys are in the frame's slot, but none opens it, and a read made for it since a
    /// frame of it last opened found them so.
    Mismatch,
}

impl Reread {
    /// Whether the keys are read.
    const fn reads(self) -> bool {
        match self {
            Self::First | Self::NewKey | Self::Replaced | Self::Due => true,
            Self::Failed | Self::Missed | Self::Mismatch => false,
        }
    }
}

/// How a radio's last read ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// With its keys.
    Keys,
    /// Without: the keys could not be read.
    Failed,
}

/// A radio's keys as last read, and when.
#[derive(Debug)]
struct Read {
    /// The keys of the last read that found them; a failed read leaves them.
    keys: Vec<InstalledKey>,
    /// When the last read was, found or failed, in the run's time.
    at: Duration,
    /// How it ended.
    ended: Ended,
    /// The slots a read was made for and missed, since a read last found them: each is read
    /// again at once only once.
    missed: HashSet<Slot>,
    /// The slots a read was made for and found keys in, since a frame of theirs last opened: a
    /// slot whose keys open nothing is read again at once only if it is not here.
    checked: HashSet<Slot>,
}

impl Read {
    /// None yet, at `at`.
    fn new(at: Duration) -> Self {
        Self {
            keys: Vec::new(),
            at,
            ended: Ended::Keys,
            missed: HashSet::new(),
            checked: HashSet::new(),
        }
    }

    /// The keys a read made for `slot` found.
    fn found(&mut self, keys: Vec<InstalledKey>, slot: Slot) {
        self.missed
            .retain(|missed| !keys.iter().any(|key| missed.holds(key)));
        if keys.iter().any(|key| slot.holds(key)) {
            self.checked.insert(slot);
        } else {
            self.missed.insert(slot);
        }
        self.keys = keys;
        self.ended = Ended::Keys;
    }

    /// A frame of `slot` opened: its next mismatch may be a new key's.
    fn opened(&mut self, slot: Slot) {
        if !self.checked.is_empty() {
            self.checked.remove(&slot);
        }
    }

    /// Whether to read again for a frame of `slot` these keys left closed for `why`, at `now`.
    fn reread(&self, slot: Slot, why: Closed, now: Duration) -> Reread {
        if now.saturating_sub(self.at) >= REREAD_AFTER {
            return Reread::Due;
        }
        match (self.ended, why) {
            (Ended::Failed, Closed::Missing | Closed::Mismatch) => Reread::Failed,
            (Ended::Keys, Closed::Mismatch) if self.checked.contains(&slot) => Reread::Mismatch,
            (Ended::Keys, Closed::Mismatch) => Reread::Replaced,
            (Ended::Keys, Closed::Missing) if self.missed.contains(&slot) => Reread::Missed,
            (Ended::Keys, Closed::Missing) => Reread::NewKey,
        }
    }
}

/// The radios' keys as last read, and when; none read yet by default.
#[derive(Debug, Default)]
pub(crate) struct KeyRing {
    radios: HashMap<Radio, Read>,
}

impl KeyRing {
    /// What `frame` carries at `now`, in the run's time: a frame in the clear as it is, a protected
    /// one decrypted with its transmitter's keys as last read; why it stays closed; or the read of
    /// its transmitter's keys it needs first.
    ///
    /// Opened again at the same `now` once that read is answered, a frame asks for no other: the
    /// marks the answer set decide it (ADR-165 item 2, ADR-169 item 2).
    pub(crate) fn open(&mut self, frame: &DataFrame<'_>, now: Duration) -> Opening {
        let (ccmp, ciphertext) = match frame.body {
            // Not a mesh frame's start: nothing batman-adv sent.
            Body::Clear(plain) => {
                return Opening::Opened(
                    payload::parse(plain, frame.msdus, frame.mesh).unwrap_or(Payload::Other),
                );
            }
            Body::Protected { ccmp, ciphertext } => (ccmp, ciphertext),
        };
        let Some(radio) = radio_of(frame.transmitter) else {
            return Opening::Closed(Unopened::NoRadio(frame.transmitter));
        };
        let slot = Slot::of(frame, ccmp.key_id);
        let nonce = Nonce {
            priority: frame.priority,
            transmitter: frame.transmitter,
            pn: ccmp.pn,
        };
        match self.try_keys(radio, frame, slot, nonce, ciphertext) {
            Ok(opened) => {
                if let Some(read) = self.radios.get_mut(&radio) {
                    read.opened(slot);
                }
                Opening::Opened(opened)
            }
            Err(why) if self.reread(radio, slot, why, now).reads() => {
                Opening::Read(KeysRequest { radio, slot })
            }
            Err(why) => Opening::Closed(why.unopened(radio, frame, slot)),
        }
    }

    /// Takes how the read `request` asked for ended, at `now`: the keys it found, or that it
    /// failed.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "taken, so each request is answered once"
    )]
    pub(crate) fn answer(&mut self, request: KeysRequest, answer: Answer, now: Duration) {
        let KeysRequest { radio, slot } = request;
        let read = self.radios.entry(radio).or_insert_with(|| Read::new(now));
        read.at = now;
        match answer {
            Answer::Found(keys) => read.found(keys, slot),
            Answer::Failed => read.ended = Ended::Failed,
        }
    }

    /// Whether to read `radio`'s keys again for a frame of `slot` they left closed for `why`.
    fn reread(&self, radio: Radio, slot: Slot, why: Closed, now: Duration) -> Reread {
        self.radios
            .get(&radio)
            .map_or(Reread::First, |read| read.reread(slot, why, now))
    }

    /// The payload of `frame`, whose key is `slot`, under the first of `radio`'s keys in that
    /// slot that gives a plaintext.
    fn try_keys(
        &self,
        radio: Radio,
        frame: &DataFrame<'_>,
        slot: Slot,
        nonce: Nonce,
        ciphertext: &[u8],
    ) -> Result<Payload, Closed> {
        let mut candidates = self
            .radios
            .get(&radio)
            .map_or(&[][..], |read| read.keys.as_slice())
            .iter()
            .filter(|key| slot.holds(key))
            .peekable();
        if candidates.peek().is_none() {
            return Err(Closed::Missing);
        }
        candidates
            .find_map(|key| {
                let plain = ccmp::decrypt(&key.key, nonce, ciphertext);
                payload::parse(&plain, frame.msdus, frame.mesh).ok()
            })
            .ok_or(Closed::Mismatch)
    }
}

/// The radio whose permanent address is `address` (04 §9, ADR-093).
fn radio_of(address: MacAddress) -> Option<Radio> {
    let (node, role) = address.decode()?;
    Some(Radio::new(node, role.band()?))
}

#[cfg(test)]
mod tests;
