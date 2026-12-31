// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The generators' datagrams (ADR-110): a 24-byte header, then zeros up to the flow's size. The
//! header says which flow and which datagram, and when it was sent on the run's clock: every
//! namespace shares simhost's one clock, so the receiver knows each datagram's one-way delay.
//! Big-endian:
//!
//! | Bytes | Field |
//! |---|---|
//! | 0–3 | magic `SKT1` |
//! | 4–7 | the flow's index in the run |
//! | 8–15 | sequence number, from 0 |
//! | 16–23 | send time, nanoseconds since the run's t = 0 |
//!
//! The header is written and read as ADR-138 does the network's headers: a `#[repr(C)]` struct of
//! the magic and network-order fields that zerocopy casts to and from bytes, laid out as the table
//! when the crate compiles. It is written into a slot of its own size ([`Header::write`]), or as
//! the field of a datagram's layout ([`Header::raw`], PTT's), so a datagram too short for it
//! cannot take it; a received one is read only if it is long enough ([`Header::read`]).

use std::mem::{offset_of, size_of};
use std::time::Duration;

use skein_sim_model::ids::FlowIndex;
use skein_sim_model::scenario::{DATAGRAM_HEADER_BYTES, DatagramSize};
use zerocopy::byteorder::network_endian::{U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned};

/// The first bytes of every datagram of a flow.
const MAGIC: [u8; 4] = *b"SKT1";
/// The header's length.
pub(super) const HEADER: usize = 24;
#[expect(
    clippy::as_conversions,
    reason = "u16 to usize widens; From is not callable in a const"
)]
const _: () = assert!(
    HEADER == DATAGRAM_HEADER_BYTES as usize,
    "the scenario's smallest datagram is the header"
);

/// A datagram's header, as the table lays it out.
#[derive(Debug, Clone, Copy, FromBytes, IntoBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
pub(super) struct RawHeader {
    magic: [u8; 4],
    flow: U32,
    seq: U64,
    sent: U64,
}

// Laid out as the table: its size is the header's, and its offsets are the table's.
const _: () = {
    assert!(size_of::<RawHeader>() == HEADER);
    assert!(offset_of!(RawHeader, flow) == 4);
    assert!(offset_of!(RawHeader, seq) == 8);
    assert!(offset_of!(RawHeader, sent) == 16);
};

/// What a datagram's header says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Header {
    /// Its flow.
    pub(super) flow: FlowIndex,
    /// Its sequence number in the flow.
    pub(super) seq: u64,
    /// When it was sent, from the run's t = 0.
    pub(super) sent: Duration,
}

impl Header {
    /// As the table lays it out.
    pub(super) fn raw(self) -> RawHeader {
        // A run lasts far less than the 584 years of nanoseconds a u64 holds.
        let sent = u64::try_from(self.sent.as_nanos()).unwrap_or(u64::MAX);
        RawHeader {
            magic: MAGIC,
            flow: U32::new(self.flow.get()),
            seq: U64::new(self.seq),
            sent: U64::new(sent),
        }
    }

    /// Writes the header into `slot`, a datagram's first [`HEADER`] bytes.
    pub(super) fn write(self, slot: &mut [u8; HEADER]) {
        *slot = zerocopy::transmute!(self.raw());
    }

    /// The header of `datagram`; `None` if it is shorter than one or is not a flow's.
    pub(super) fn read(datagram: &[u8]) -> Option<Self> {
        let (header, _) = RawHeader::ref_from_prefix(datagram).ok()?;
        if header.magic != MAGIC {
            return None;
        }
        Some(Self {
            flow: FlowIndex::from(header.flow.get()),
            seq: header.seq.get(),
            sent: Duration::from_nanos(header.sent.get()),
        })
    }
}

/// A datagram a flow sends (ADR-110): the header, then zeros up to its size. Made of a
/// [`DatagramSize`], which is at least the header's [`HEADER`] bytes (asserted above).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Outgoing {
    bytes: Vec<u8>,
}

impl Outgoing {
    /// A datagram of `size`.
    pub(super) fn new(size: DatagramSize) -> Self {
        Self {
            bytes: vec![0; usize::from(size.get())],
        }
    }

    /// Its bytes, with `header` at their start.
    #[expect(
        clippy::expect_used,
        reason = "made of a DatagramSize, at least DATAGRAM_HEADER_BYTES, which is HEADER (asserted)"
    )]
    pub(super) fn with(&mut self, header: Header) -> &[u8] {
        let slot = self
            .bytes
            .first_chunk_mut()
            .expect("a datagram has room for its header");
        header.write(slot);
        &self.bytes
    }
}

#[cfg(test)]
mod tests;
