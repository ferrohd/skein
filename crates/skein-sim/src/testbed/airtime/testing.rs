// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Records and frames for the tests, written byte by byte as wmediumd and the kernel write them.

use std::collections::HashMap;
use std::future::{self, Future};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use skein_common::identity::MacAddress;

use super::keys::{InstalledKey, InstalledKeys, KeysError};
use crate::testbed::plan::Radio;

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
        out.extend_from_slice(&2_u16.to_le_bytes());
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

/// The keys of frames in the clear: none is ever read.
#[derive(Debug, Clone, Copy)]
pub(super) struct NoKeys;

impl InstalledKeys for NoKeys {
    async fn keys(&self, radio: Radio) -> Result<Vec<InstalledKey>, KeysError> {
        unimplemented!("not reachable from frames in the clear: {radio}")
    }
}

/// Each radio's keys as a test sets them, or why they cannot be read.
type Scripted = HashMap<Radio, Result<Vec<InstalledKey>, String>>;

/// The radios' keys as a test sets them: a radio missing has none; each read is recorded.
#[derive(Debug, Clone, Default)]
pub(super) struct FakeKeys {
    keys: Arc<Mutex<Scripted>>,
    reads: Arc<Mutex<Vec<Radio>>>,
}

impl FakeKeys {
    /// `radio`'s keys from now on.
    pub(super) fn set(&self, radio: Radio, keys: Vec<InstalledKey>) {
        self.keys.lock().expect("the keys").insert(radio, Ok(keys));
    }

    /// `radio`'s keys cannot be read from now on.
    pub(super) fn fail(&self, radio: Radio) {
        self.keys
            .lock()
            .expect("the keys")
            .insert(radio, Err(format!("{radio}'s keys are gone")));
    }

    /// The radios whose keys were read, in order.
    pub(super) fn reads(&self) -> Vec<Radio> {
        self.reads.lock().expect("the reads").clone()
    }
}

impl InstalledKeys for FakeKeys {
    fn keys(
        &self,
        radio: Radio,
    ) -> impl Future<Output = Result<Vec<InstalledKey>, KeysError>> + Send {
        self.reads.lock().expect("the reads").push(radio);
        future::ready(match self.keys.lock().expect("the keys").get(&radio) {
            None => Ok(Vec::new()),
            Some(Ok(keys)) => Ok(keys.clone()),
            Some(Err(why)) => Err(KeysError::Read {
                path: PathBuf::from(format!("/sys/kernel/debug/ieee80211/{radio}/keys")),
                source: io::Error::other(why.clone()),
            }),
        })
    }
}
