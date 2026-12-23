// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! wmediumd's frame records (ADR-112, ADR-113; Skein's patch 0006, `frames.h`): one datagram per frame the
//! medium queues, checked once, here, into a [`Transmission`]. Every field is little-endian:
//!
//! | offset | size | field |
//! |---|---|---|
//! | 0 | 4 | magic `SKFR` |
//! | 4 | 2 | version, 2 |
//! | 6 | 2 | header length, 48 + 8 n |
//! | 8 | 8 | start on the medium, `CLOCK_MONOTONIC` (ns) |
//! | 16 | 4 | the time wmediumd charges the medium (µs) |
//! | 20 | 4 | records of the frame's band lost since the last one sent |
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

use skein_common::identity::{MacAddress, MacRole};
use skein_common::regulatory::Band;
use thiserror::Error;

use super::phy::{Rate, Spectrum, UnknownRate};

const MAGIC: &[u8; 4] = b"SKFR";
/// Version 2: version 1's fields, with up to 512 bytes of the frame (ADR-113).
const VERSION: u16 = 2;
/// The header before the attempts, and each attempt (bytes).
const HEADER: usize = 48;
const ATTEMPT: usize = 8;
/// The most attempts a record carries (`IEEE80211_TX_MAX_RATES`, `frames.h`).
const MAX_ATTEMPTS: usize = 4;
/// The most bytes of a frame a record carries (`frames.h`).
pub const MAX_PREFIX: usize = 512;
/// `HWSIM_TX_CTL_NO_ACK`: sent without asking for an ACK.
const NO_ACK: u32 = 1 << 1;
/// `HWSIM_TX_STAT_ACK`: acknowledged; wmediumd sets it on every group-addressed frame too.
const STAT_ACK: u32 = 1 << 2;
/// A frame on the medium, as wmediumd sent it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transmission {
    /// When it started on the medium, on `CLOCK_MONOTONIC`.
    pub start: Duration,
    /// The band of the radio that sent it, whose medium it kept (ADR-096): the band of the
    /// transmitter's 04 §9 address, else of the frequency.
    pub band: Band,
    /// The band it went on, by its frequency.
    pub spectrum: Spectrum,
    /// The radio that sent it.
    pub transmitter: MacAddress,
    /// What came back.
    pub outcome: Outcome,
    /// The rates it was tried at, in order.
    pub attempts: Vec<Attempt>,
    /// Its length (bytes).
    pub length: u64,
    /// Its first bytes.
    pub prefix: Vec<u8>,
    /// Records of its band wmediumd lost before it: frames not accounted.
    pub lost: u32,
}

/// Tries at one rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attempt {
    /// The rate.
    pub rate: Rate,
    /// How often.
    pub tries: NonZeroU8,
    /// wmediumd's TXTIME of one try.
    pub txtime: Duration,
}

/// What a frame's sender heard back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It asked for no ACK (`HWSIM_TX_CTL_NO_ACK`).
    NoAck,
    /// An ACK, at its last try; for a group-addressed frame, which has none, sent.
    Acknowledged,
    /// No ACK after its last try.
    Unacknowledged,
}

/// Why a datagram is no frame record.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RecordError {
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
    /// A frequency of no band.
    #[error("{0} MHz is no band's")]
    Frequency(u32),
    /// A rate of no band.
    #[error("a rate")]
    Rate(#[from] UnknownRate),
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
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Short { .. } => "record-short",
            Self::Magic => "record-magic",
            Self::Version(_) => "record-version",
            Self::Header { .. } => "record-header",
            Self::Frequency(_) => "record-frequency",
            Self::Rate(_) => "record-rate",
            Self::NoTry => "record-no-try",
            Self::Prefix { .. } => "record-prefix",
        }
    }
}

/// The little-endian fields of a datagram.
struct Fields<'d>(&'d [u8]);

impl Fields<'_> {
    fn bytes<const N: usize>(&self, at: usize) -> [u8; N] {
        let mut bytes = [0; N];
        if let Some(field) = self.0.get(at..at.saturating_add(N)) {
            bytes.copy_from_slice(field);
        }
        bytes
    }

    fn u16(&self, at: usize) -> u16 {
        u16::from_le_bytes(self.bytes(at))
    }

    fn u32(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.bytes(at))
    }

    fn u64(&self, at: usize) -> u64 {
        u64::from_le_bytes(self.bytes(at))
    }
}

impl Transmission {
    /// The frame of wmediumd's record `datagram`.
    ///
    /// # Errors
    /// [`RecordError`] for a datagram that is no version-1 record, or whose frequency, rates or
    /// tries no frame has.
    pub fn parse(datagram: &[u8]) -> Result<Self, RecordError> {
        let short = RecordError::Short {
            length: datagram.len(),
        };
        if datagram.len() < HEADER {
            return Err(short);
        }
        let fields = Fields(datagram);
        if fields.bytes::<4>(0) != *MAGIC {
            return Err(RecordError::Magic);
        }
        let version = fields.u16(4);
        if version != VERSION {
            return Err(RecordError::Version(version));
        }
        let header = usize::from(fields.u16(6));
        let attempts = fields.bytes::<1>(44)[0];
        let count = usize::from(attempts);
        if count > MAX_ATTEMPTS || header != HEADER.saturating_add(ATTEMPT.saturating_mul(count)) {
            return Err(RecordError::Header {
                header,
                attempts: count,
            });
        }
        let length = u64::from(fields.u16(42));
        let carried = usize::from(fields.u16(46));
        let prefix = datagram
            .get(header..header.saturating_add(carried))
            .ok_or(short)?;
        if carried > MAX_PREFIX || u64::try_from(carried).map_or(true, |bytes| bytes > length) {
            return Err(RecordError::Prefix {
                bytes: carried,
                length,
            });
        }
        let frequency = fields.u32(24);
        let spectrum = Spectrum::of_mhz(frequency).ok_or(RecordError::Frequency(frequency))?;
        let transmitter = MacAddress::new(fields.bytes(36));
        let band = match transmitter.decode() {
            Some((_, MacRole::Mesh24)) => Band::Mesh24,
            Some((_, MacRole::Mesh5)) => Band::Mesh5,
            Some((_, MacRole::Bridge | MacRole::UsbDevice | MacRole::UsbHostFallback)) | None => {
                match spectrum {
                    Spectrum::Ghz2_4 => Band::Mesh24,
                    Spectrum::Ghz5 | Spectrum::Ghz6 => Band::Mesh5,
                }
            }
        };
        let flags = fields.u32(28);
        let outcome = if flags & NO_ACK != 0 {
            Outcome::NoAck
        } else if flags & STAT_ACK != 0 {
            Outcome::Acknowledged
        } else {
            Outcome::Unacknowledged
        };
        let attempts = (0..count)
            .map(|i| {
                let at = HEADER.saturating_add(ATTEMPT.saturating_mul(i));
                let [index, tries] = fields.bytes::<2>(at);
                let rate = Rate::decode(
                    i8::from_le_bytes([index]),
                    fields.u16(at.saturating_add(2)),
                    spectrum,
                )?;
                Ok(Attempt {
                    rate,
                    tries: NonZeroU8::new(tries).ok_or(RecordError::NoTry)?,
                    txtime: Duration::from_micros(u64::from(fields.u32(at.saturating_add(4)))),
                })
            })
            .collect::<Result<_, RecordError>>()?;
        Ok(Self {
            start: Duration::from_nanos(fields.u64(8)),
            band,
            spectrum,
            transmitter,
            outcome,
            attempts,
            length,
            prefix: prefix.to_vec(),
            lost: fields.u32(20),
        })
    }
}

#[cfg(test)]
mod tests;
