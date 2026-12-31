// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Records and frames for the tests, written byte by byte as wmediumd and the kernel write them.

use std::collections::HashMap;
use std::future::{self, Future};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use proptest::prelude::*;
use proptest::sample::Index;
use skein_common::identity::{MacAddress, MacRole};
use skein_common::regulatory::Band;
use skein_common::testing::node_id;

use super::account::Second;
use super::ccmp::{KeyId, TemporalKey};
use super::counter::{AirtimeCore, BasicRatesOf, Recorded, Undecrypted};
use super::debugfs::{InstalledKeys, KeysError};
use super::frame::DataFrame;
use super::keys::{Decided, Holder, InstalledKey, KeyRing, Opening};
use super::payload::Payload;
use super::record::Sender;
use super::recorded;
use super::units::RunSecond;
use crate::testbed::lock;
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

/// Node `n`'s `mesh24` address (04 §9), which its frames on 2.4 GHz carry.
pub(super) fn mesh24(n: u8) -> MacAddress {
    node_id(n).mac(MacRole::Mesh24)
}

/// The broadcast address.
pub(super) fn broadcast() -> MacAddress {
    MacAddress::new([0xff; 6])
}

/// A probe request (management, subtype 4).
pub(super) const PROBE_REQUEST: u8 = 0x40;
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
/// An extension frame (type 3, subtype 0: a DMG beacon).
pub(super) const EXTENSION: u8 = 0x0c;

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
        lock(&self.keys).insert(radio, Ok(keys));
    }

    /// `radio`'s keys cannot be read from now on.
    pub(super) fn fail(&self, radio: Radio) {
        lock(&self.keys).insert(radio, Err(format!("{radio}'s keys are gone")));
    }

    /// The radios whose keys were read, in order.
    pub(super) fn reads(&self) -> Vec<Radio> {
        lock(&self.reads).clone()
    }

    /// What `frame` carries at `now` (run time), the ring's request answered from these keys as
    /// the airtime's loop answers it: a frame whose keys cannot be read stays closed with the
    /// read's error.
    pub(super) fn open(
        &self,
        ring: &mut KeyRing,
        frame: &DataFrame<'_>,
        now: Duration,
    ) -> Result<Payload, Undecrypted> {
        let decided = match ring.open(Sender::of(frame.transmitter), frame, now) {
            Opening::Decided(decided) => decided,
            Opening::Read(request) => {
                let read = self.read(request.radio());
                ring.answer(request, read, now)
                    .map_err(Undecrypted::Unread)?
            }
        };
        match decided {
            Decided::Opened(opened) => Ok(opened),
            Decided::Closed(e) => Err(Undecrypted::Unopened(e)),
        }
    }

    /// Hands `core` `datagram`, received at `now` (run time), its request answered from these
    /// keys as the airtime's loop answers it.
    pub(super) fn record(&self, core: &mut AirtimeCore, datagram: &[u8], now: Duration) {
        if let Recorded::Read(pending) = core.record(datagram, now) {
            let read = self.read(pending.request().radio());
            core.answer(pending, read, now);
        }
    }

    /// `radio`'s keys, recorded as read.
    fn read(&self, radio: Radio) -> Result<Vec<InstalledKey>, KeysError> {
        lock(&self.reads).push(radio);
        match lock(&self.keys).get(&radio) {
            None => Ok(Vec::new()),
            Some(Ok(keys)) => Ok(keys.clone()),
            Some(Err(why)) => Err(KeysError::Read {
                path: PathBuf::from(format!("/sys/kernel/debug/ieee80211/{radio}/keys")),
                source: io::Error::other(why.clone()),
            }),
        }
    }
}

impl InstalledKeys for FakeKeys {
    fn keys(
        &self,
        radio: Radio,
    ) -> impl Future<Output = Result<Vec<InstalledKey>, KeysError>> + Send {
        future::ready(self.read(radio))
    }
}

/// The first bytes of each recorded frame ([`recorded::FRAMES`]).
pub(super) fn recorded_frames() -> Vec<Vec<u8>> {
    recorded::FRAMES
        .iter()
        .map(|(_, _, frame)| hex::decode(frame).expect("hex"))
        .collect()
}

/// `seconds` by their number, n for the second from t = n s.
pub(super) fn numbered(seconds: Vec<(RunSecond, Second)>) -> Vec<(u64, Second)> {
    seconds
        .into_iter()
        .map(|(at, second)| (at.start().as_secs(), second))
        .collect()
}

/// The run's t = 0 on `CLOCK_MONOTONIC`, in the tests that feed the airtime records.
pub(super) const ZERO: Duration = Duration::from_secs(1000);

/// A core with no basic rates, of a run whose t = 0 is [`ZERO`].
pub(super) fn core() -> AirtimeCore {
    AirtimeCore::new(BasicRatesOf::new(), ZERO)
}

/// `ms` from t = 0 on `CLOCK_MONOTONIC` (ns).
pub(super) fn at(ms: u64) -> u64 {
    u64::try_from(ZERO.saturating_add(Duration::from_millis(ms)).as_nanos()).expect("ns")
}

/// wmediumd's TXTIME of a 200-byte beacon at 6 Mb/s on 5 GHz (µs): 20 + 4 ⌈(16 + 1600 + 6) / 24⌉.
pub(super) const BEACON_TXTIME: u32 = 292;

/// The record of a 200-byte beacon of node `n`'s `mesh5` at `ms` from t = 0, with wmediumd's
/// TXTIME `txtime` µs.
pub(super) fn beacon(n: u8, ms: u64, txtime: u32) -> Vec<u8> {
    let me = node_id(n).mac(MacRole::Mesh5);
    RecordBytes {
        attempts: vec![(0, 1, 0, txtime)],
        ..RecordBytes::new(me, at(ms), frame(BEACON, broadcast(), me, &[0; 12]), 200)
    }
    .bytes()
}

/// wmediumd's TXTIMEs of the tries of a recorded frame's record (µs), by its band.
#[derive(Debug, Clone, Copy)]
enum Txtimes {
    /// On 2.4 GHz: at 24 Mb/s, then at HT20 MCS 7.
    Mesh24(u32, u32),
    /// On 5 GHz: at 6 Mb/s.
    Mesh5(u32),
}

/// wmediumd's TXTIMEs of each recorded frame's record ([`recorded_records`]), in
/// [`recorded::FRAMES`]' order, worked out by hand from the frame's length L without its FCS
/// (17.4.3, 19.4.3, ADR-117):
/// - on 2.4 GHz at 24 Mb/s, 20 + 4 ⌈(16 + 8 L + 6) / 96⌉ + 6; at HT20 MCS 7, one stream of 64-QAM
///   5/6 (52 · 6 · 5/6 = 260 bits a symbol), 20 + 8 + 4 + 4 + 4 ⌈(16 + 8 L + 6) / 260⌉ + 6;
/// - on 5 GHz at 6 Mb/s, 20 + 4 ⌈(16 + 8 L + 6) / 24⌉.
const RECORDED_TXTIMES: [Txtimes; recorded::FRAMES.len()] = [
    // 106 bytes: 20 + 4 ⌈870 / 96⌉ + 6 = 20 + 40 + 6; 36 + 4 ⌈870 / 260⌉ + 6 = 36 + 16 + 6.
    Txtimes::Mesh24(66, 58),
    // 124 bytes: 20 + 4 ⌈1014 / 96⌉ + 6 = 20 + 44 + 6; 36 + 4 ⌈1014 / 260⌉ + 6 = 36 + 16 + 6.
    Txtimes::Mesh24(70, 58),
    // 168 bytes: 20 + 4 ⌈1366 / 96⌉ + 6 = 20 + 60 + 6; 36 + 4 ⌈1366 / 260⌉ + 6 = 36 + 24 + 6.
    Txtimes::Mesh24(86, 66),
    // 124 bytes: 20 + 4 ⌈1014 / 24⌉ = 20 + 172.
    Txtimes::Mesh5(192),
    // 168 bytes: 20 + 4 ⌈1366 / 24⌉ = 20 + 228.
    Txtimes::Mesh5(248),
    // 76 bytes: 20 + 4 ⌈630 / 96⌉ + 6 = 20 + 28 + 6; 36 + 4 ⌈630 / 260⌉ + 6 = 36 + 12 + 6.
    Txtimes::Mesh24(54, 54),
    // 76 bytes: 20 + 4 ⌈630 / 24⌉ = 20 + 108.
    Txtimes::Mesh5(128),
    // 262 bytes: 20 + 4 ⌈2118 / 96⌉ + 6 = 20 + 92 + 6; 36 + 4 ⌈2118 / 260⌉ + 6 = 36 + 36 + 6.
    Txtimes::Mesh24(118, 78),
    // 262 bytes: 20 + 4 ⌈2118 / 24⌉ = 20 + 356.
    Txtimes::Mesh5(376),
    // 129 bytes: 20 + 4 ⌈1054 / 96⌉ + 6 = 20 + 44 + 6; 36 + 4 ⌈1054 / 260⌉ + 6 = 36 + 20 + 6.
    Txtimes::Mesh24(70, 62),
    // 150 bytes: 20 + 4 ⌈1222 / 96⌉ + 6 = 20 + 52 + 6; 36 + 4 ⌈1222 / 260⌉ + 6 = 36 + 20 + 6.
    Txtimes::Mesh24(78, 62),
    // 132 bytes: 20 + 4 ⌈1078 / 96⌉ + 6 = 20 + 48 + 6; 36 + 4 ⌈1078 / 260⌉ + 6 = 36 + 20 + 6.
    Txtimes::Mesh24(74, 62),
    // 132 bytes: 20 + 4 ⌈1078 / 24⌉ = 20 + 180.
    Txtimes::Mesh5(200),
    // 112 bytes: 20 + 4 ⌈918 / 96⌉ + 6 = 20 + 40 + 6; 36 + 4 ⌈918 / 260⌉ + 6 = 36 + 16 + 6.
    Txtimes::Mesh24(66, 58),
    // 112 bytes: 20 + 4 ⌈918 / 24⌉ = 20 + 156.
    Txtimes::Mesh5(176),
    // The first 512 bytes, the record's length here: 20 + 4 ⌈4118 / 96⌉ + 6 = 20 + 172 + 6;
    // 36 + 4 ⌈4118 / 260⌉ + 6 = 36 + 64 + 6.
    Txtimes::Mesh24(198, 106),
    // 114 bytes: 20 + 4 ⌈934 / 96⌉ + 6 = 20 + 40 + 6; 36 + 4 ⌈934 / 260⌉ + 6 = 36 + 16 + 6.
    Txtimes::Mesh24(66, 58),
    // 122 bytes: 20 + 4 ⌈998 / 96⌉ + 6 = 20 + 44 + 6; 36 + 4 ⌈998 / 260⌉ + 6 = 36 + 16 + 6.
    Txtimes::Mesh24(70, 58),
];

/// A record wmediumd would send of each recorded frame ([`recorded::FRAMES`]), at 100 ms, its
/// length its first bytes', at the rates its band's records carry, with their TXTIMEs worked out
/// by hand ([`RECORDED_TXTIMES`]): on 2.4 GHz once at 24 Mb/s, then twice at HT20 MCS 7; on 5 GHz
/// once at 6 Mb/s.
pub(super) fn recorded_records() -> Vec<Vec<u8>> {
    recorded::FRAMES
        .iter()
        .zip(recorded_frames())
        .zip(RECORDED_TXTIMES)
        .map(|((&(case, ..), prefix), txtimes)| {
            let transmitter = MacAddress::new(prefix[10..16].try_into().expect("an address"));
            let length = u16::try_from(prefix.len()).expect("a short frame");
            let band = transmitter.decode().and_then(|(_, role)| role.band());
            let (freq, attempts) = match (band, txtimes) {
                (Some(Band::Mesh24), Txtimes::Mesh24(ofdm, ht)) => {
                    (2462, vec![(8, 1, 0, ofdm), (7, 2, 1 << 3, ht)])
                }
                (Some(Band::Mesh5), Txtimes::Mesh5(ofdm)) => (5180, vec![(0, 1, 0, ofdm)]),
                (band, txtimes) => panic!("{case}: {txtimes:?} for {band:?}"),
            };
            RecordBytes {
                freq,
                attempts,
                ..RecordBytes::new(transmitter, at(100), prefix, length)
            }
            .bytes()
        })
        .collect()
}

/// A CCMP-128 key of Key ID `id` for the station `peer`, `None` for the radio's own group key.
pub(super) fn installed(id: u8, peer: Option<&str>, key: &str) -> InstalledKey {
    InstalledKey {
        id: KeyId::new(id).expect("an ID"),
        holder: peer.map_or(Holder::Group, |peer| {
            Holder::Station(peer.parse().expect("a MAC"))
        }),
        key: TemporalKey::from_hex(key).expect("a key"),
    }
}

/// The keys of the recorded run ([`recorded::KEYS`]), each radio's.
pub(super) fn recorded_keys() -> FakeKeys {
    let fake = FakeKeys::default();
    for band in [Band::Mesh24, Band::Mesh5] {
        for n in [1, 4] {
            let keys = recorded::KEYS
                .iter()
                .filter(|(of, on, ..)| *of == n && *on == band)
                .map(|&(_, _, id, peer, key)| installed(id, peer, key))
                .collect();
            fake.set(Radio::new(node_id(n), band), keys);
        }
    }
    fake
}

/// Where an edit goes.
#[derive(Debug, Clone)]
enum At {
    /// The byte at this offset, or the last one.
    Offset(usize),
    /// Any byte.
    Anywhere(Index),
}

impl At {
    /// The offset in `length` bytes, if there is one.
    fn of(&self, length: usize) -> Option<usize> {
        match (self, length.checked_sub(1)) {
            (_, None) => None,
            (Self::Offset(at), Some(last)) => Some((*at).min(last)),
            (Self::Anywhere(index), Some(_)) => Some(index.index(length)),
        }
    }
}

/// A change of a few bytes.
#[derive(Debug, Clone)]
enum Edit {
    /// The byte at one place becomes another.
    Set(At, u8),
    /// A byte comes in before one place.
    Insert(At, u8),
    /// The byte at one place goes.
    Remove(At),
    /// The bytes end before one place.
    Cut(At),
}

impl Edit {
    fn apply(&self, bytes: &mut Vec<u8>) {
        let length = bytes.len();
        match self {
            Self::Set(at, byte) => {
                if let Some(slot) = at.of(length).and_then(|at| bytes.get_mut(at)) {
                    *slot = *byte;
                }
            }
            Self::Insert(at, byte) => bytes.insert(at.of(length).unwrap_or(0), *byte),
            Self::Remove(at) => {
                if let Some(at) = at.of(length) {
                    bytes.remove(at);
                }
            }
            Self::Cut(at) => bytes.truncate(at.of(length).unwrap_or(0)),
        }
    }
}

/// One of `seeds` after a few edits, most of them in its first `header` bytes: the inputs a parser
/// meets that are almost right.
pub(in crate::testbed) fn mutated(
    seeds: Vec<Vec<u8>>,
    header: usize,
) -> impl Strategy<Value = Vec<u8>> {
    let at = prop_oneof![
        3 => (0..header).prop_map(At::Offset),
        1 => any::<Index>().prop_map(At::Anywhere),
    ];
    let edit = prop_oneof![
        6 => (at.clone(), any::<u8>()).prop_map(|(at, byte)| Edit::Set(at, byte)),
        1 => (at.clone(), any::<u8>()).prop_map(|(at, byte)| Edit::Insert(at, byte)),
        1 => at.clone().prop_map(Edit::Remove),
        1 => at.prop_map(Edit::Cut),
    ];
    (
        prop::sample::select(seeds),
        prop::collection::vec(edit, 1..6),
    )
        .prop_map(|(mut bytes, edits)| {
            for edit in &edits {
                edit.apply(&mut bytes);
            }
            bytes
        })
}
