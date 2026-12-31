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
//! when the crate compiles.

use std::mem::{offset_of, size_of};
use std::time::Duration;

use skein_sim_model::ids::FlowIndex;
use skein_sim_model::scenario::DATAGRAM_HEADER_BYTES;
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
struct RawHeader {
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
    /// Writes the header at the start of `datagram`, which is at least [`HEADER`] long.
    pub(super) fn write(self, datagram: &mut [u8]) {
        // A run lasts far less than the 584 years of nanoseconds a u64 holds.
        let sent = u64::try_from(self.sent.as_nanos()).unwrap_or(u64::MAX);
        let header = RawHeader {
            magic: MAGIC,
            flow: U32::new(self.flow.get()),
            seq: U64::new(self.seq),
            sent: U64::new(sent),
        };
        if let Some(slot) = datagram.get_mut(..HEADER) {
            slot.copy_from_slice(header.as_bytes());
        }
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #[test]
        fn a_header_reads_back_as_written_whatever_follows_it(
            flow in any::<u32>(),
            seq in any::<u64>(),
            nanos in any::<u64>(),
            tail in proptest::collection::vec(any::<u8>(), 0..64),
        ) {
            let header = Header {
                flow: FlowIndex::from(flow),
                seq,
                sent: Duration::from_nanos(nanos),
            };
            let mut datagram = vec![0; HEADER];
            datagram.extend(&tail);
            header.write(&mut datagram);
            prop_assert_eq!(Header::read(&datagram), Some(header));
            prop_assert_eq!(&datagram[HEADER..], &tail[..]);
        }
    }

    #[test]
    fn the_header_is_big_endian_after_the_magic() {
        let mut datagram = [0xff; 30];
        Header {
            flow: FlowIndex::from(2),
            seq: 0x0102_0304_0506_0708,
            sent: Duration::from_millis(1500),
        }
        .write(&mut datagram);
        assert_eq!(
            datagram,
            [
                b'S', b'K', b'T', b'1', 0, 0, 0, 2, 1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 0, 0x59, 0x68,
                0x2f, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff
            ]
        );
    }

    #[test]
    fn a_datagram_too_short_or_without_the_magic_is_not_a_flows() {
        let mut datagram = [0; HEADER];
        Header {
            flow: FlowIndex::from(0),
            seq: 1,
            sent: Duration::ZERO,
        }
        .write(&mut datagram);
        assert!(Header::read(&datagram).is_some());
        assert_eq!(Header::read(&datagram[..HEADER - 1]), None, "too short");
        let mut other = datagram;
        other[0] = b'X';
        assert_eq!(Header::read(&other), None, "not the magic");
    }
}
