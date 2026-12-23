// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Records and frames for the tests, written byte by byte as wmediumd and the kernel write them.

use skein_common::identity::MacAddress;

/// A frame record (`frames.h`).
#[derive(Debug, Clone)]
pub(super) struct RecordBytes {
    pub(super) start_ns: u64,
    pub(super) charge_us: u32,
    pub(super) lost: u32,
    pub(super) freq: u32,
    pub(super) flags: u32,
    pub(super) transmitter: MacAddress,
    pub(super) length: u16,
    /// Rate index, tries, rate flags, TXTIME (µs).
    pub(super) attempts: Vec<(i8, u8, u16, u32)>,
    pub(super) prefix: Vec<u8>,
}

/// `HWSIM_TX_STAT_ACK`.
pub(super) const ACKED: u32 = 1 << 2;
/// `HWSIM_TX_CTL_NO_ACK`.
pub(super) const NO_ACK: u32 = 1 << 1;

impl RecordBytes {
    /// A frame of `prefix`, `length` bytes long, from `transmitter` on 5180 MHz at `start_ns`,
    /// acknowledged, tried once at 6 Mb/s.
    pub(super) fn new(
        transmitter: MacAddress,
        start_ns: u64,
        prefix: Vec<u8>,
        length: u16,
    ) -> Self {
        Self {
            start_ns,
            charge_us: 78,
            lost: 0,
            freq: 5180,
            flags: ACKED,
            transmitter,
            length,
            attempts: vec![(0, 1, 0, 44)],
            prefix,
        }
    }

    /// The datagram.
    pub(super) fn bytes(&self) -> Vec<u8> {
        let attempts = u8::try_from(self.attempts.len()).expect("a few attempts");
        let header = 8_u16.saturating_mul(u16::from(attempts)).saturating_add(48);
        let mut out = Vec::new();
        out.extend_from_slice(b"SKFR");
        out.extend_from_slice(&1_u16.to_le_bytes());
        out.extend_from_slice(&header.to_le_bytes());
        out.extend_from_slice(&self.start_ns.to_le_bytes());
        out.extend_from_slice(&self.charge_us.to_le_bytes());
        out.extend_from_slice(&self.lost.to_le_bytes());
        out.extend_from_slice(&self.freq.to_le_bytes());
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.extend_from_slice(&(-60_i32).to_le_bytes());
        out.extend_from_slice(&self.transmitter.octets());
        out.extend_from_slice(&self.length.to_le_bytes());
        out.push(attempts);
        out.push(0);
        let prefix = u16::try_from(self.prefix.len()).expect("a short prefix");
        out.extend_from_slice(&prefix.to_le_bytes());
        for &(index, tries, flags, txtime) in &self.attempts {
            out.extend_from_slice(&index.to_le_bytes());
            out.push(tries);
            out.extend_from_slice(&flags.to_le_bytes());
            out.extend_from_slice(&txtime.to_le_bytes());
        }
        out.extend_from_slice(&self.prefix);
        out
    }
}

/// An 802.11 header of frame control `control` (its first byte) to `receiver` from `transmitter`,
/// then `body`.
pub(super) fn frame(
    control: u8,
    receiver: MacAddress,
    transmitter: MacAddress,
    body: &[u8],
) -> Vec<u8> {
    let mut out = vec![control, 0, 0, 0];
    out.extend_from_slice(&receiver.octets());
    out.extend_from_slice(&transmitter.octets());
    out.extend_from_slice(&transmitter.octets());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(body);
    out
}

/// The broadcast address.
pub(super) fn broadcast() -> MacAddress {
    MacAddress::new([0xff; 6])
}

/// A beacon (management, subtype 8).
pub(super) const BEACON: u8 = 0x80;
/// An authentication frame (management, subtype 11).
pub(super) const AUTHENTICATION: u8 = 0xb0;
/// An action frame (management, subtype 13).
pub(super) const ACTION: u8 = 0xd0;
/// A `QoS` data frame (data, subtype 8).
pub(super) const QOS_DATA: u8 = 0x88;
/// A `QoS` Null frame (data, subtype 12).
pub(super) const QOS_NULL: u8 = 0xc8;
/// A Block Ack Request (control, subtype 8).
pub(super) const BLOCK_ACK_REQUEST: u8 = 0x84;
