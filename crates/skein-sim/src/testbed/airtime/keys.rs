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
//! ([`super::debugfs`]) and hands the request back with the read's result
//! ([`KeyRing::answer`]), which decides the frame. The keys are read the first time a radio's
//! frame needs them, and again when none opens a frame (ADR-165, ADR-169):
//! - at once, when the frame's key is missing and no read has missed it since it was last there: a
//!   new peering's keys are in debugfs before its first frame (`ieee80211_key_link` adds a key's
//!   directory before it returns, and `wpa_supplicant` installs the keys before the peer link is
//!   established, the first that mesh sends unicast data on), so one read finds them;
//! - at once, when keys are in the frame's slot but none opens it, and no read has been made for it
//!   since a frame of it last opened: a peering made again took the old key out and put a new one
//!   in since the last read (the kernel never replaces a key in place in a mesh: the old station
//!   and its keys go first), so one read finds the new one;
//! - otherwise at most every [`REREAD_AFTER`], and a failed read waits as long.
//!
//! Each decision to read again or not keeps its reason ([`Reread`]): a request carries why it
//! reads, and the ring counts every decision by its reason ([`Rereads`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::time::Duration;

use skein_common::identity::MacAddress;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::ccmp::{self, KeyId, Nonce, TemporalKey};
use super::frame::{Addressing, Body, DataFrame, Mesh, Msdus};
use super::payload::{self, Payload};
use super::record::Sender;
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
    /// The station it is installed for, or none.
    pub(crate) holder: Holder,
    /// The key.
    pub(crate) key: TemporalKey,
}

/// The station a radio's key is installed for (mac80211's key `station` link), or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Holder {
    /// No station: the radio's own group key, which opens its frames to a group.
    Group,
    /// A peer: the pairwise key, which opens the radio's frames to that peer, or the peer's
    /// group key.
    Station(MacAddress),
}

/// A protected frame that no key opens.
#[derive(Debug, Error)]
pub(crate) enum Unopened {
    /// Its transmitter is no node's radio.
    #[error("{0} is no node's radio")]
    NoRadio(MacAddress),
    /// Its transmitter has no key for it.
    #[error("{radio} has no key with ID {id} for {receiver}")]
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
pub(crate) enum Opening<'p> {
    /// Decided from its transmitter's keys as last read.
    Decided(Decided),
    /// Its transmitter's keys are read first: [`KeyRing::answer`] decides it with what the read
    /// found.
    Read(KeysRequest<'p>),
}

/// What a frame carries, or why it stays closed.
#[derive(Debug)]
#[must_use = "a frame's payload, or why it stays closed"]
pub(crate) enum Decided {
    /// What it carries: a frame in the clear as it is, a protected one decrypted with its
    /// transmitter's keys.
    Opened(Payload),
    /// No key of its transmitter opens it.
    Closed(Unopened),
}

/// A request to read a radio's keys for a protected frame (ADR-165, ADR-169), with the frame as
/// the ring tries keys on it, and why it reads. Only the ring makes one, and [`KeyRing::answer`]
/// takes it, so a frame is decided after one read at most.
#[derive(Debug)]
#[must_use = "the frame is decided only by the request's answer"]
pub(crate) struct KeysRequest<'p> {
    frame: Sealed<'p>,
    reason: ReadReason,
}

impl KeysRequest<'_> {
    /// The radio whose keys are read.
    #[must_use]
    pub(crate) const fn radio(&self) -> Radio {
        self.frame.radio
    }

    /// Why they are read.
    #[must_use]
    pub(crate) const fn reason(&self) -> ReadReason {
        self.reason
    }
}

/// A protected frame of a node's radio, as the ring tries that radio's keys on it.
#[derive(Debug, Clone, Copy)]
struct Sealed<'p> {
    /// Its transmitter.
    radio: Radio,
    /// The key it needs.
    slot: Slot,
    /// Its receiver.
    receiver: MacAddress,
    /// Its nonce.
    nonce: Nonce,
    /// The ciphertext's first bytes.
    ciphertext: &'p [u8],
    /// How its MSDUs are carried.
    msdus: Msdus,
    /// Whether it carries Mesh Control.
    mesh: Mesh,
}

/// The key a protected frame needs among its transmitter's: the key of its receiver, or of no
/// station for a frame to a group, with its Key ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Slot {
    holder: Holder,
    id: KeyId,
}

impl Slot {
    /// The slot of `frame`, whose Key ID is `id`.
    const fn of(frame: &DataFrame<'_>, id: KeyId) -> Self {
        let holder = match Addressing::of(frame.receiver) {
            Addressing::Individual => Holder::Station(frame.receiver),
            Addressing::Group => Holder::Group,
        };
        Self { holder, id }
    }

    /// Whether `key` is in this slot.
    fn holds(self, key: &InstalledKey) -> bool {
        key.id == self.id && key.holder == self.holder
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
    /// As the problem of `frame`.
    const fn unopened(self, frame: &Sealed<'_>) -> Unopened {
        match self {
            Self::Missing => Unopened::NoKey {
                radio: frame.radio,
                receiver: frame.receiver,
                id: frame.slot.id,
            },
            Self::Mismatch => Unopened::Mismatch(frame.radio),
        }
    }
}

/// Whether a radio's keys are read again for a frame they did not open, and why (ADR-165,
/// ADR-169).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Reread {
    /// Read now.
    Now(ReadReason),
    /// Not yet: the frame stays closed under the keys as last read.
    Not(HoldReason),
}

impl fmt::Display for Reread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Now(reason) => reason.fmt(f),
            Self::Not(reason) => reason.fmt(f),
        }
    }
}

/// Why a radio's keys are read for a frame (ADR-165, ADR-169). The text form is the status's.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ReadReason {
    /// The radio's keys were never read.
    #[strum(to_string = "first")]
    First,
    /// The frame's key is missing, and no read has missed it since it was last there, so it may
    /// have come since the last read, as a new peering's key does.
    #[strum(to_string = "new-key")]
    NewKey,
    /// Keys are in the frame's slot but none opens it, and no read has been made for it since a
    /// frame of it last opened, so its key may have been replaced since the last read, as a
    /// peering made again replaces it.
    #[strum(to_string = "replaced")]
    Replaced,
    /// [`REREAD_AFTER`] has passed since the last read.
    #[strum(to_string = "due")]
    Due,
}

impl TextForm for ReadReason {
    const WHAT: &'static str = "key read reason";
}

/// Why a radio's keys are not read again yet for a frame they leave closed (ADR-165, ADR-169).
/// The text form is the status's.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum HoldReason {
    /// The last read failed, and a failed read waits as long as a good one.
    #[strum(to_string = "failed")]
    Failed,
    /// The frame's key is missing, and a read since it was last there missed it.
    #[strum(to_string = "missed")]
    Missed,
    /// Keys are in the frame's slot, but none opens it, and a read made for it since a frame of it
    /// last opened found them so.
    #[strum(to_string = "mismatch")]
    Mismatch,
}

impl TextForm for HoldReason {
    const WHAT: &'static str = "key hold reason";
}

/// How often the ring decided whether to read a radio's keys again, by each decision's reason:
/// `first:4,new-key:1,missed:2`, in [`Reread`]'s order, or `none`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Rereads(BTreeMap<Reread, u64>);

impl Rereads {
    /// One more decision for `reread`.
    fn add(&mut self, reread: Reread) {
        let count = self.0.entry(reread).or_default();
        *count = count.saturating_add(1);
    }
}

impl fmt::Display for Rereads {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut counts = self.0.iter();
        let Some((first, count)) = counts.next() else {
            return f.write_str("none");
        };
        write!(f, "{first}:{count}")?;
        counts.try_for_each(|(reread, count)| write!(f, ",{reread}:{count}"))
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
        #[expect(
            clippy::disallowed_methods,
            reason = "the predicate reads only its slot and the keys, so the set's order reaches nothing"
        )]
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
            return Reread::Now(ReadReason::Due);
        }
        match (self.ended, why) {
            (Ended::Failed, Closed::Missing | Closed::Mismatch) => Reread::Not(HoldReason::Failed),
            (Ended::Keys, Closed::Mismatch) if self.checked.contains(&slot) => {
                Reread::Not(HoldReason::Mismatch)
            }
            (Ended::Keys, Closed::Mismatch) => Reread::Now(ReadReason::Replaced),
            (Ended::Keys, Closed::Missing) if self.missed.contains(&slot) => {
                Reread::Not(HoldReason::Missed)
            }
            (Ended::Keys, Closed::Missing) => Reread::Now(ReadReason::NewKey),
        }
    }
}

/// The radios' keys as last read, and when, and how often each reason decided whether to read
/// them again; none read yet by default.
#[derive(Debug, Default)]
pub(crate) struct KeyRing {
    radios: HashMap<Radio, Read>,
    rereads: Rereads,
}

impl KeyRing {
    /// What `frame`, sent by `sender`, carries at `now`, in the run's time, or why it stays
    /// closed, decided from its transmitter's keys as last read: a frame in the clear as it is, a
    /// protected one decrypted; or the read of its transmitter's keys it needs first.
    pub(crate) fn open<'p>(
        &mut self,
        sender: Sender,
        frame: &DataFrame<'p>,
        now: Duration,
    ) -> Opening<'p> {
        let (ccmp, ciphertext) = match frame.body {
            // Not a mesh frame's start: nothing batman-adv sent.
            Body::Clear(plain) => {
                return Opening::Decided(Decided::Opened(
                    payload::parse(plain, frame.msdus, frame.mesh).unwrap_or(Payload::Other),
                ));
            }
            Body::Protected { ccmp, ciphertext } => (ccmp, ciphertext),
        };
        let radio = match sender {
            Sender::Radio(radio) => radio,
            Sender::Node(_) | Sender::Other => {
                return Opening::Decided(Decided::Closed(Unopened::NoRadio(frame.transmitter)));
            }
        };
        let sealed = Sealed {
            radio,
            slot: Slot::of(frame, ccmp.key_id),
            receiver: frame.receiver,
            nonce: Nonce {
                priority: frame.priority,
                transmitter: frame.transmitter,
                pn: ccmp.pn,
            },
            ciphertext,
            msdus: frame.msdus,
            mesh: frame.mesh,
        };
        let why = match self.try_keys(&sealed) {
            Ok(opened) => return Opening::Decided(self.decide(&sealed, Ok(opened))),
            Err(why) => why,
        };
        let reread = self.reread(radio, sealed.slot, why, now);
        self.rereads.add(reread);
        match reread {
            Reread::Now(reason) => Opening::Read(KeysRequest {
                frame: sealed,
                reason,
            }),
            Reread::Not(_) => Opening::Decided(self.decide(&sealed, Err(why))),
        }
    }

    /// What the frame of `request` carries, or why it stays closed, decided at `now` with the keys
    /// `read`, the read the request asked for, found. Its marks then decide the slot's later
    /// frames (ADR-165 item 2, ADR-169 item 2).
    ///
    /// # Errors
    /// `read`'s error, if it failed: its frame stays closed, and the radio's keys are read again
    /// only as after a read that found them.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "taken, so a request decides its frame once"
    )]
    pub(crate) fn answer<E>(
        &mut self,
        request: KeysRequest<'_>,
        read: Result<Vec<InstalledKey>, E>,
        now: Duration,
    ) -> Result<Decided, E> {
        let frame = request.frame;
        let last = self
            .radios
            .entry(frame.radio)
            .or_insert_with(|| Read::new(now));
        last.at = now;
        match read {
            Ok(keys) => last.found(keys, frame.slot),
            Err(e) => {
                last.ended = Ended::Failed;
                return Err(e);
            }
        }
        let tried = self.try_keys(&frame);
        Ok(self.decide(&frame, tried))
    }

    /// How often each reason decided whether to read a radio's keys again.
    #[must_use]
    pub(crate) const fn rereads(&self) -> &Rereads {
        &self.rereads
    }

    /// `frame`, which its radio's keys as last read opened or left closed as `tried`: a frame of
    /// its slot that opened clears the slot's mark.
    fn decide(&mut self, frame: &Sealed<'_>, tried: Result<Payload, Closed>) -> Decided {
        match tried {
            Ok(opened) => {
                if let Some(read) = self.radios.get_mut(&frame.radio) {
                    read.opened(frame.slot);
                }
                Decided::Opened(opened)
            }
            Err(why) => Decided::Closed(why.unopened(frame)),
        }
    }

    /// Whether to read `radio`'s keys again for a frame of `slot` they left closed for `why`.
    fn reread(&self, radio: Radio, slot: Slot, why: Closed, now: Duration) -> Reread {
        self.radios
            .get(&radio)
            .map_or(Reread::Now(ReadReason::First), |read| {
                read.reread(slot, why, now)
            })
    }

    /// The payload of `frame` under the first of its radio's keys in its slot that gives a
    /// plaintext.
    fn try_keys(&self, frame: &Sealed<'_>) -> Result<Payload, Closed> {
        let mut candidates = self
            .radios
            .get(&frame.radio)
            .map_or(&[][..], |read| read.keys.as_slice())
            .iter()
            .filter(|key| frame.slot.holds(key))
            .peekable();
        if candidates.peek().is_none() {
            return Err(Closed::Missing);
        }
        candidates
            .find_map(|key| {
                let plain = ccmp::decrypt(&key.key, frame.nonce, frame.ciphertext);
                payload::parse(&plain, frame.msdus, frame.mesh).ok()
            })
            .ok_or(Closed::Mismatch)
    }
}

#[cfg(test)]
mod tests;
