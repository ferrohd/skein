// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! wmediumd's frame records (ADR-112, ADR-113; Skein's patch 0006, `frames.h`): one datagram per frame the
//! medium queues, checked once, here, into a [`Transmission`]. The numbers from C headers, `frames.h`'s and hwsim's,
//! are each a constant whose doc comment starts with its C name, asserted against the patched headers by
//! `checks.header-numbers`. The layout below has no C struct to cite with `sizeof` or `offsetof`: the patch writes
//! the record field by field, so `FRAMES_HEADER` and `FRAMES_ATTEMPT` check its sizes, and the VM tests `wmediumd`
//! and `sim-airtime` its fields, end to end (`frames.h`'s `struct frame_attempt` is wmediumd's attempt in memory, not
//! the record's). The header and the attempts are read as ADR-138 reads the network's headers: `#[repr(C)]` structs
//! of bytes and little-endian fields that zerocopy casts from the datagram, never past its bytes, their sizes those
//! two constants and their offsets the table's, asserted when the crate compiles. Every field is little-endian:
//!
//! | offset | size | field |
//! |---|---|---|
//! | 0 | 4 | magic `SKFR` |
//! | 4 | 2 | version, 2 |
//! | 6 | 2 | header length, 48 + 8 n |
//! | 8 | 8 | start on the medium, `CLOCK_MONOTONIC` (ns) |
//! | 16 | 4 | the time wmediumd charges the medium (µs) |
//! | 20 | 4 | records of the band of the frame's frequency (2.4 GHz or other) lost since the last one sent, while there was a reader |
//! | 24 | 4 | frequency (MHz) |
//! | 28 | 4 | `HWSIM_TX_CTL_*` and `HWSIM_TX_STAT_*` flags |
//! | 32 | 4 | signal (dBm) |
//! | 36 | 6 | transmitter: the frame's second address |
//! | 42 | 2 | frame length (bytes) |
//! | 44 | 1 | n, attempts |
//! | 45 | 1 | 0 |
//! | 46 | 2 | bytes of the frame that follow the attempts, at most 512 |
//! | 48 | 8 n | each attempt: rate index (i8), tries (u8), `MAC80211_HWSIM_TX_RC_*` flags (u16), TXTIME of a try (µs) (u32) |
//! | 48 + 8 n | | the frame's first bytes |

use std::mem::{offset_of, size_of};
use std::num::NonZeroU8;
use std::time::Duration;

use skein_common::identity::{MacAddress, NodeId};
use skein_common::non_empty::NonEmpty;
use skein_common::regulatory::Band;
use thiserror::Error;
use zerocopy::byteorder::little_endian::{I32, U16, U32, U64};
use zerocopy::{FromBytes, Immutable, KnownLayout, Unaligned};

use super::phy::{Rate, Spectrum, UnknownRate};
use crate::testbed::plan::Radio;
use crate::testbed::wire::ETH_ALEN;

const MAGIC: &[u8; 4] = b"SKFR";
/// `FRAMES_VERSION`: version 1's fields, with up to 512 bytes of the frame (ADR-113).
const VERSION: u16 = 2;
/// `FRAMES_HEADER`: the header before the attempts (bytes).
const HEADER: usize = 48;
/// `FRAMES_ATTEMPT`: each attempt (bytes).
const ATTEMPT: usize = 8;
/// `FRAMES_MAX_ATTEMPTS`: the most attempts a record carries, mac80211's `IEEE80211_TX_MAX_RATES`.
const MAX_ATTEMPTS: usize = 4;
/// `FRAMES_MAX_PREFIX`: the most bytes of a frame a record carries.
pub(crate) const MAX_PREFIX: usize = 512;
/// The longest record: its header, every attempt and the most bytes of its frame.
pub(crate) const MAX_RECORD: usize = HEADER + ATTEMPT * MAX_ATTEMPTS + MAX_PREFIX;
/// `HWSIM_TX_CTL_NO_ACK`: sent without asking for an ACK.
const NO_ACK: u32 = 1 << 1;
/// `HWSIM_TX_STAT_ACK`: acknowledged; wmediumd sets it on every group-addressed frame too.
const STAT_ACK: u32 = 1 << 2;

/// A record's header: the table's fields before the attempts.
#[derive(Debug, Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct RawHeader {
    magic: [u8; 4],
    version: U16,
    header_length: U16,
    start: U64,
    // The time wmediumd charges: its model, not the air's (ADR-112 item 3).
    _charge: U32,
    lost: U32,
    frequency: U32,
    flags: U32,
    _signal: I32,
    transmitter: [u8; ETH_ALEN],
    frame_length: U16,
    attempt_count: u8,
    _zero: u8,
    prefix_length: U16,
}

/// An attempt: rate index, tries, `MAC80211_HWSIM_TX_RC_*` flags and TXTIME of a try (µs).
#[derive(Debug, Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct RawAttempt {
    index: i8,
    tries: u8,
    flags: U16,
    txtime: U32,
}

// Each struct is laid out as the module's table, `frames.h`'s: its size is the constant that
// `checks.header-numbers` asserts against `frames.h`, and its offsets are the table's.
const _: () = {
    assert!(size_of::<RawHeader>() == HEADER);
    assert!(offset_of!(RawHeader, version) == 4);
    assert!(offset_of!(RawHeader, header_length) == 6);
    assert!(offset_of!(RawHeader, start) == 8);
    assert!(offset_of!(RawHeader, _charge) == 16);
    assert!(offset_of!(RawHeader, lost) == 20);
    assert!(offset_of!(RawHeader, frequency) == 24);
    assert!(offset_of!(RawHeader, flags) == 28);
    assert!(offset_of!(RawHeader, _signal) == 32);
    assert!(offset_of!(RawHeader, transmitter) == 36);
    assert!(offset_of!(RawHeader, frame_length) == 42);
    assert!(offset_of!(RawHeader, attempt_count) == 44);
    assert!(offset_of!(RawHeader, _zero) == 45);
    assert!(offset_of!(RawHeader, prefix_length) == 46);
    assert!(size_of::<RawAttempt>() == ATTEMPT);
    assert!(offset_of!(RawAttempt, tries) == 1);
    assert!(offset_of!(RawAttempt, flags) == 2);
    assert!(offset_of!(RawAttempt, txtime) == 4);
};

/// A frame on the medium, as wmediumd sent it, borrowing its first bytes from the record. Only
/// [`Transmission::parse`] makes one: each of its rates is one of its band, it was tried at least
/// once, and it carries at most 512 of its bytes and no more than it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Transmission<'d> {
    start: Duration,
    band: Band,
    spectrum: Spectrum,
    sender: Sender,
    outcome: Outcome,
    attempts: NonEmpty<Attempt>,
    length: u64,
    prefix: &'d [u8],
    lost: Lost,
}

/// Who sent a frame: its transmitter's address decoded (04 §9, ADR-093), once, as the record is
/// read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sender {
    /// A node's radio: the address of its band's mesh interface.
    Radio(Radio),
    /// Another of a node's addresses, of no band's: no radio has one.
    Node(NodeId),
    /// An address no node has.
    Other,
}

impl Sender {
    /// Who sends from `transmitter`.
    #[must_use]
    pub(crate) fn of(transmitter: MacAddress) -> Self {
        match transmitter.decode() {
            Some((node, role)) => match role.band() {
                Some(band) => Self::Radio(Radio::new(node, band)),
                None => Self::Node(node),
            },
            None => Self::Other,
        }
    }

    /// The node, if a node sends.
    #[must_use]
    pub(crate) const fn node(self) -> Option<NodeId> {
        match self {
            Self::Radio(radio) => Some(radio.node()),
            Self::Node(node) => Some(node),
            Self::Other => None,
        }
    }
}

/// The records wmediumd lost before a frame's, all of one band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Lost {
    /// Their band, as wmediumd counts them: of the frame's frequency, 2.4 GHz or other
    /// (`frames.c`), whatever radio sent them.
    pub(crate) band: Band,
    /// How many.
    pub(crate) records: u32,
}

/// Tries at one rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Attempt {
    rate: Rate,
    tries: NonZeroU8,
    txtime: Duration,
}

impl Attempt {
    /// The attempt of a record's `raw` one on `spectrum`.
    fn decode(raw: RawAttempt, spectrum: Spectrum) -> Result<Self, RecordError> {
        Ok(Self {
            rate: Rate::decode(raw.index, raw.flags.get(), spectrum)?,
            tries: NonZeroU8::new(raw.tries).ok_or(RecordError::NoTry)?,
            txtime: Duration::from_micros(u64::from(raw.txtime.get())),
        })
    }

    /// The rate.
    #[must_use]
    pub(crate) const fn rate(&self) -> Rate {
        self.rate
    }

    /// How often.
    #[must_use]
    pub(crate) const fn tries(&self) -> NonZeroU8 {
        self.tries
    }

    /// wmediumd's TXTIME of one try.
    #[must_use]
    pub(crate) const fn txtime(&self) -> Duration {
        self.txtime
    }
}

/// What a frame's sender heard back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// It asked for no ACK (`HWSIM_TX_CTL_NO_ACK`).
    NoAck,
    /// An ACK, at its last try; for a group-addressed frame, which has none, sent.
    Acknowledged,
    /// No ACK after its last try.
    Unacknowledged,
}

/// Why a datagram is no frame record.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum RecordError {
    /// Shorter than its header says.
    #[error("{length} bytes: shorter than its header")]
    Short {
        /// Its length.
        length: usize,
    },
    /// Not a record.
    #[error("no frame record")]
    Magic,
    /// Another version of the record.
    #[error("frame record version {0}")]
    Version(u16),
    /// A header whose length is not its attempts'.
    #[error("a {header}-byte header with {attempts} attempts")]
    Header {
        /// The header's length.
        header: usize,
        /// Its attempts.
        attempts: usize,
    },
    /// Longer than its header and the frame's bytes: bytes past the record, as a datagram longer
    /// than the longest record has once the buffer cuts it.
    #[error("{length} bytes: longer than its header and the frame's bytes, {expected}")]
    Length {
        /// Its length.
        length: usize,
        /// Its header's and the frame's bytes.
        expected: usize,
    },
    /// A frequency of no band.
    #[error("{0} MHz is no band's")]
    Frequency(u32),
    /// A rate of no band.
    #[error("a rate")]
    Rate(#[from] UnknownRate),
    /// A frame never tried.
    #[error("no attempt")]
    NoAttempt,
    /// An attempt without a try.
    #[error("an attempt without a try")]
    NoTry,
    /// More frame bytes than the frame has, or the record allows.
    #[error("{bytes} bytes of a {length}-byte frame")]
    Prefix {
        /// The bytes carried.
        bytes: usize,
        /// The frame's length.
        length: u64,
    },
}

impl RecordError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Short { .. } => "record-short",
            Self::Magic => "record-magic",
            Self::Version(_) => "record-version",
            Self::Header { .. } => "record-header",
            Self::Length { .. } => "record-length",
            Self::Frequency(_) => "record-frequency",
            Self::Rate(_) => "record-rate",
            Self::NoAttempt => "record-no-attempt",
            Self::NoTry => "record-no-try",
            Self::Prefix { .. } => "record-prefix",
        }
    }
}

impl<'d> Transmission<'d> {
    /// The frame of wmediumd's record `datagram`.
    ///
    /// # Errors
    /// [`RecordError`] for a datagram that is no version-2 record, whose length is not its
    /// header's and frame bytes', or whose frequency, rates or tries no frame has.
    pub(crate) fn parse(datagram: &'d [u8]) -> Result<Self, RecordError> {
        let short = RecordError::Short {
            length: datagram.len(),
        };
        let Ok((raw, rest)) = RawHeader::ref_from_prefix(datagram) else {
            return Err(short);
        };
        if raw.magic != *MAGIC {
            return Err(RecordError::Magic);
        }
        let version = raw.version.get();
        if version != VERSION {
            return Err(RecordError::Version(version));
        }
        let header = usize::from(raw.header_length.get());
        let count = usize::from(raw.attempt_count);
        if count > MAX_ATTEMPTS || header != HEADER.saturating_add(ATTEMPT.saturating_mul(count)) {
            return Err(RecordError::Header {
                header,
                attempts: count,
            });
        }
        let Ok((attempts, rest)) = <[RawAttempt]>::ref_from_prefix_with_elems(rest, count) else {
            return Err(short);
        };
        let carried = usize::from(raw.prefix_length.get());
        let (prefix, rest) = rest.split_at_checked(carried).ok_or(short)?;
        if !rest.is_empty() {
            return Err(RecordError::Length {
                length: datagram.len(),
                expected: header.saturating_add(carried),
            });
        }
        let length = raw.frame_length.get();
        if carried > MAX_PREFIX || prefix.len() > usize::from(length) {
            return Err(RecordError::Prefix {
                bytes: carried,
                length: u64::from(length),
            });
        }
        let frequency = raw.frequency.get();
        let spectrum = Spectrum::of_mhz(frequency).ok_or(RecordError::Frequency(frequency))?;
        // The frequency's band as wmediumd has two: 2.4 GHz, and other (`frames.c`).
        let of_frequency = match spectrum {
            Spectrum::Ghz2_4 => Band::Mesh24,
            Spectrum::Ghz5 | Spectrum::Ghz6 => Band::Mesh5,
        };
        let sender = Sender::of(MacAddress::new(raw.transmitter));
        let band = match sender {
            Sender::Radio(radio) => radio.band(),
            Sender::Node(_) | Sender::Other => of_frequency,
        };
        let flags = raw.flags.get();
        let outcome = if flags & NO_ACK != 0 {
            Outcome::NoAck
        } else if flags & STAT_ACK != 0 {
            Outcome::Acknowledged
        } else {
            Outcome::Unacknowledged
        };
        let (first, rest) = attempts.split_first().ok_or(RecordError::NoAttempt)?;
        let mut tried = NonEmpty::with_capacity(Attempt::decode(*first, spectrum)?, attempts.len());
        for attempt in rest {
            tried.push(Attempt::decode(*attempt, spectrum)?);
        }
        Ok(Self {
            start: Duration::from_nanos(raw.start.get()),
            band,
            spectrum,
            sender,
            outcome,
            attempts: tried,
            length: u64::from(length),
            prefix,
            lost: Lost {
                band: of_frequency,
                records: raw.lost.get(),
            },
        })
    }

    /// When it started on the medium, on `CLOCK_MONOTONIC`.
    #[must_use]
    pub(crate) const fn start(&self) -> Duration {
        self.start
    }

    /// The band of the radio that sent it, whose medium it kept (ADR-096): the band of the
    /// transmitter's 04 §9 address, else of the frequency.
    #[must_use]
    pub(crate) const fn band(&self) -> Band {
        self.band
    }

    /// The band it went on, by its frequency.
    #[must_use]
    pub(crate) const fn spectrum(&self) -> Spectrum {
        self.spectrum
    }

    /// Who sent it, by its transmitter's address.
    #[must_use]
    pub(crate) const fn sender(&self) -> Sender {
        self.sender
    }

    /// What came back.
    #[must_use]
    pub(crate) const fn outcome(&self) -> Outcome {
        self.outcome
    }

    /// The rates it was tried at, in order.
    #[must_use]
    pub(crate) const fn attempts(&self) -> &NonEmpty<Attempt> {
        &self.attempts
    }

    /// Its length (bytes).
    #[must_use]
    pub(crate) const fn length(&self) -> u64 {
        self.length
    }

    /// Its first bytes: at most [`MAX_PREFIX`], and no more than its length.
    #[must_use]
    pub(crate) const fn prefix(&self) -> &'d [u8] {
        self.prefix
    }

    /// The records of its frequency's band wmediumd lost before it: frames not accounted.
    #[must_use]
    pub(crate) const fn lost(&self) -> Lost {
        self.lost
    }
}

#[cfg(test)]
mod tests;
