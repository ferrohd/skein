// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! wmediumd's frame records (ADR-112, ADR-113; Skein's patch 0006, `frames.h`): one datagram per frame the
//! medium queues, checked once, here, into a [`Transmission`]. The numbers from C headers, `frames.h`'s and hwsim's,
//! are each a constant whose doc comment starts with its C name, asserted against the patched headers by
//! `checks.header-numbers`. The layout below has no C struct to cite with `sizeof` or `offsetof`: the patch writes
//! the record field by field, so `FRAMES_HEADER` and `FRAMES_ATTEMPT` check its sizes, and the VM tests `wmediumd`
//! and `sim-airtime` its fields, end to end (`frames.h`'s `struct frame_attempt` is wmediumd's attempt in memory, not
//! the record's). Every field is little-endian:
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

use std::num::NonZeroU8;
use std::time::Duration;

use skein_common::identity::MacAddress;
use skein_common::non_empty::NonEmpty;
use skein_common::regulatory::Band;
use thiserror::Error;

use super::phy::{Rate, Spectrum, UnknownRate};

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

/// A frame on the medium, as wmediumd sent it, borrowing its first bytes from the record. Only
/// [`Transmission::parse`] makes one: each of its rates is one of its band, it was tried at least
/// once, and it carries at most 512 of its bytes and no more than it has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Transmission<'d> {
    start: Duration,
    band: Band,
    spectrum: Spectrum,
    transmitter: MacAddress,
    outcome: Outcome,
    attempts: NonEmpty<Attempt>,
    length: u64,
    prefix: &'d [u8],
    lost: Lost,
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
    /// The attempt of a record's 8 bytes `bytes` on `spectrum`: rate index (i8), tries (u8),
    /// `MAC80211_HWSIM_TX_RC_*` flags (u16) and TXTIME of a try (µs) (u32).
    fn decode(bytes: [u8; ATTEMPT], spectrum: Spectrum) -> Result<Self, RecordError> {
        let [index, tries, f0, f1, t0, t1, t2, t3] = bytes;
        Ok(Self {
            rate: Rate::decode(
                i8::from_le_bytes([index]),
                u16::from_le_bytes([f0, f1]),
                spectrum,
            )?,
            tries: NonZeroU8::new(tries).ok_or(RecordError::NoTry)?,
            txtime: Duration::from_micros(u64::from(u32::from_le_bytes([t0, t1, t2, t3]))),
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

/// A datagram's little-endian fields, read in order: a field the datagram ends before is
/// [`RecordError::Short`].
#[derive(Debug)]
struct Fields<'d> {
    rest: &'d [u8],
    /// The datagram's length.
    length: usize,
}

impl<'d> Fields<'d> {
    const fn new(datagram: &'d [u8]) -> Self {
        Self {
            rest: datagram,
            length: datagram.len(),
        }
    }

    const fn short(&self) -> RecordError {
        RecordError::Short {
            length: self.length,
        }
    }

    /// The next `N` bytes.
    fn array<const N: usize>(&mut self) -> Result<[u8; N], RecordError> {
        let (&field, rest) = self.rest.split_first_chunk::<N>().ok_or(self.short())?;
        self.rest = rest;
        Ok(field)
    }

    /// The next `count` bytes.
    fn bytes(&mut self, count: usize) -> Result<&'d [u8], RecordError> {
        let (field, rest) = self.rest.split_at_checked(count).ok_or(self.short())?;
        self.rest = rest;
        Ok(field)
    }

    fn u8(&mut self) -> Result<u8, RecordError> {
        self.array().map(u8::from_le_bytes)
    }

    fn u16(&mut self) -> Result<u16, RecordError> {
        self.array().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Result<u32, RecordError> {
        self.array().map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Result<u64, RecordError> {
        self.array().map(u64::from_le_bytes)
    }
}

impl<'d> Transmission<'d> {
    /// The frame of wmediumd's record `datagram`.
    ///
    /// # Errors
    /// [`RecordError`] for a datagram that is no version-2 record, whose length is not its
    /// header's and frame bytes', or whose frequency, rates or tries no frame has.
    pub(crate) fn parse(datagram: &'d [u8]) -> Result<Self, RecordError> {
        let mut fields = Fields::new(datagram);
        if datagram.len() < HEADER {
            return Err(fields.short());
        }
        if fields.array()? != *MAGIC {
            return Err(RecordError::Magic);
        }
        let version = fields.u16()?;
        if version != VERSION {
            return Err(RecordError::Version(version));
        }
        let header = usize::from(fields.u16()?);
        let start = Duration::from_nanos(fields.u64()?);
        // The time wmediumd charges: its model, not the air's (ADR-112 item 3).
        fields.array::<4>()?;
        let lost = fields.u32()?;
        let frequency = fields.u32()?;
        let flags = fields.u32()?;
        // The signal.
        fields.array::<4>()?;
        let transmitter = MacAddress::new(fields.array()?);
        let length = fields.u16()?;
        let count = usize::from(fields.u8()?);
        // 0.
        fields.array::<1>()?;
        let carried = usize::from(fields.u16()?);
        if count > MAX_ATTEMPTS || header != HEADER.saturating_add(ATTEMPT.saturating_mul(count)) {
            return Err(RecordError::Header {
                header,
                attempts: count,
            });
        }
        let attempts = fields.bytes(ATTEMPT.saturating_mul(count))?;
        let prefix = fields.bytes(carried)?;
        if !fields.rest.is_empty() {
            return Err(RecordError::Length {
                length: datagram.len(),
                expected: header.saturating_add(carried),
            });
        }
        if carried > MAX_PREFIX || prefix.len() > usize::from(length) {
            return Err(RecordError::Prefix {
                bytes: carried,
                length: u64::from(length),
            });
        }
        let spectrum = Spectrum::of_mhz(frequency).ok_or(RecordError::Frequency(frequency))?;
        // The frequency's band as wmediumd has two: 2.4 GHz, and other (`frames.c`).
        let of_frequency = match spectrum {
            Spectrum::Ghz2_4 => Band::Mesh24,
            Spectrum::Ghz5 | Spectrum::Ghz6 => Band::Mesh5,
        };
        let band = transmitter
            .decode()
            .and_then(|(_, role)| role.band())
            .unwrap_or(of_frequency);
        let outcome = if flags & NO_ACK != 0 {
            Outcome::NoAck
        } else if flags & STAT_ACK != 0 {
            Outcome::Acknowledged
        } else {
            Outcome::Unacknowledged
        };
        // `ATTEMPT · count` bytes: no remainder.
        let (attempts, _) = attempts.as_chunks::<ATTEMPT>();
        let (first, rest) = attempts.split_first().ok_or(RecordError::NoAttempt)?;
        let mut tried = NonEmpty::with_capacity(Attempt::decode(*first, spectrum)?, attempts.len());
        for attempt in rest {
            tried.push(Attempt::decode(*attempt, spectrum)?);
        }
        Ok(Self {
            start,
            band,
            spectrum,
            transmitter,
            outcome,
            attempts: tried,
            length: u64::from(length),
            prefix,
            lost: Lost {
                band: of_frequency,
                records: lost,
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

    /// The radio that sent it.
    #[must_use]
    pub(crate) const fn transmitter(&self) -> MacAddress {
        self.transmitter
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
