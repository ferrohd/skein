// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of wmediumd's records.

use skein_common::config::NodeId;
use skein_common::identity::{MacAddress, MacRole};

use super::*;
use crate::testbed::airtime::phy::{GuardInterval, Mcs, Ofdm, Spectrum, Width};
use crate::testbed::airtime::testing::{ACKED, NO_ACK, QOS_DATA, RecordBytes, broadcast, frame};

fn node(n: u8) -> NodeId {
    NodeId::new(n).expect("a node ID")
}

fn unicast() -> RecordBytes {
    let me = node(1).mac(MacRole::Mesh5);
    let peer = node(4).mac(MacRole::Mesh5);
    RecordBytes {
        flags: ACKED,
        lost: 3,
        // HT40 MCS 15 twice, then MCS 7 once.
        attempts: vec![
            (15, 2, (1 << 3) | (1 << 5), 92),
            (7, 1, (1 << 3) | (1 << 5), 132),
        ],
        ..RecordBytes::new(me, 5_000_000_123, frame(QOS_DATA, peer, me, &[0; 30]), 1500)
    }
}

#[test]
fn a_record_is_the_frames_start_band_transmitter_outcome_attempts_and_first_bytes() {
    let record = unicast();
    let transmission = Transmission::parse(&record.bytes()).expect("a record");
    let ht40 = |mcs, streams| Rate::Ht {
        mcs: Mcs::new(mcs).expect("an MCS"),
        streams,
        width: Width::Mhz40,
        guard: GuardInterval::Long,
    };
    assert_eq!(
        transmission,
        Transmission {
            start: Duration::from_nanos(5_000_000_123),
            band: Band::Mesh5,
            spectrum: Spectrum::Ghz5,
            transmitter: node(1).mac(MacRole::Mesh5),
            outcome: Outcome::Acknowledged,
            attempts: vec![
                Attempt {
                    rate: ht40(7, 2),
                    tries: NonZeroU8::new(2).expect("tries"),
                    txtime: Duration::from_micros(92),
                },
                Attempt {
                    rate: ht40(7, 1),
                    tries: NonZeroU8::MIN,
                    txtime: Duration::from_micros(132),
                },
            ],
            length: 1500,
            prefix: record.prefix.clone(),
            lost: 3,
        }
    );
}

#[test]
fn the_outcome_is_what_the_flags_say() {
    for (flags, outcome) in [
        (ACKED, Outcome::Acknowledged),
        (0, Outcome::Unacknowledged),
        (NO_ACK, Outcome::NoAck),
        (NO_ACK | ACKED, Outcome::NoAck),
    ] {
        let record = RecordBytes { flags, ..unicast() };
        let parsed = Transmission::parse(&record.bytes()).expect("a record");
        assert_eq!(parsed.outcome, outcome, "flags {flags:#x}");
    }
}

#[test]
fn a_2_4_ghz_record_decodes_its_rates_on_that_band() {
    let record = RecordBytes {
        freq: 2412,
        attempts: vec![(4, 1, 0, 44)],
        ..RecordBytes::new(
            node(1).mac(MacRole::Mesh24),
            0,
            frame(QOS_DATA, broadcast(), node(1).mac(MacRole::Mesh24), &[]),
            100,
        )
    };
    let parsed = Transmission::parse(&record.bytes()).expect("a record");
    assert_eq!(parsed.band, Band::Mesh24);
    assert_eq!(parsed.attempts[0].rate, Rate::Ofdm(Ofdm::Mbps6));
}

#[test]
fn a_datagram_that_is_no_record_of_a_frame_is_refused() {
    let good = unicast().bytes();
    let with = |at: usize, bytes: &[u8]| {
        let mut changed = good.clone();
        changed[at..at + bytes.len()].copy_from_slice(bytes);
        changed
    };
    for (case, datagram, kind) in [
        ("shorter than a header", good[..47].to_vec(), "record-short"),
        ("another magic", with(0, b"SKFX"), "record-magic"),
        (
            "version 1, 256 bytes at most",
            with(4, &1_u16.to_le_bytes()),
            "record-version",
        ),
        (
            "a header for one attempt with two",
            with(6, &56_u16.to_le_bytes()),
            "record-header",
        ),
        ("five attempts", with(44, &[5]), "record-header"),
        (
            "3 GHz",
            with(24, &3000_u32.to_le_bytes()),
            "record-frequency",
        ),
        (
            "a rate past 5 GHz's",
            RecordBytes {
                attempts: vec![(8, 1, 0, 44)],
                ..unicast()
            }
            .bytes(),
            "record-rate",
        ),
        (
            "no try",
            RecordBytes {
                attempts: vec![(0, 0, 0, 44)],
                ..unicast()
            }
            .bytes(),
            "record-no-try",
        ),
        (
            "more bytes than the frame has",
            RecordBytes {
                length: 10,
                ..unicast()
            }
            .bytes(),
            "record-prefix",
        ),
        (
            "cut short of its bytes",
            good[..good.len() - 1].to_vec(),
            "record-short",
        ),
        (
            "513 bytes of a longer frame",
            RecordBytes {
                length: 1500,
                prefix: vec![0; MAX_PREFIX + 1],
                ..unicast()
            }
            .bytes(),
            "record-prefix",
        ),
    ] {
        let refused = Transmission::parse(&datagram).expect_err(case);
        assert_eq!(refused.kind(), kind, "{case}: {refused}");
    }
}

#[test]
fn a_frame_counts_on_its_radios_band_and_goes_by_its_frequencys_rules() {
    let mesh5 = node(1).mac(MacRole::Mesh5);
    let eud = node(1).mac(MacRole::UsbDevice);
    let other = MacAddress::new([0x0a, 0, 0, 0, 0, 1]);
    for (case, transmitter, freq, band, spectrum) in [
        (
            "mesh5's scan on 6 GHz",
            mesh5,
            6415,
            Band::Mesh5,
            Spectrum::Ghz6,
        ),
        (
            "mesh5's scan on 2.4 GHz",
            mesh5,
            2437,
            Band::Mesh5,
            Spectrum::Ghz2_4,
        ),
        (
            "no radio's address on 2.4 GHz",
            other,
            2412,
            Band::Mesh24,
            Spectrum::Ghz2_4,
        ),
        (
            "no radio's address on 5 GHz",
            eud,
            5180,
            Band::Mesh5,
            Spectrum::Ghz5,
        ),
    ] {
        let record = RecordBytes {
            freq,
            attempts: vec![(4, 1, 0, 0)],
            ..RecordBytes::new(
                transmitter,
                0,
                frame(QOS_DATA, broadcast(), transmitter, &[]),
                100,
            )
        };
        let parsed = Transmission::parse(&record.bytes()).expect(case);
        assert_eq!((parsed.band, parsed.spectrum), (band, spectrum), "{case}");
    }
}

#[test]
fn a_record_carries_up_to_a_frames_first_512_bytes() {
    let record = RecordBytes {
        length: 1500,
        prefix: vec![0x88; MAX_PREFIX],
        ..unicast()
    };
    let parsed = Transmission::parse(&record.bytes()).expect("512 bytes");
    assert_eq!(parsed.prefix.len(), 512);
}
