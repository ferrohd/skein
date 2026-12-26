// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of wmediumd's records.

use proptest::prelude::*;
use skein_common::identity::{MacAddress, MacRole};
use skein_common::testing::node_id;

use super::*;
use crate::testbed::airtime::phy::{Ofdm, Spectrum};
use crate::testbed::airtime::testing::{
    ACKED, NO_ACK, QOS_DATA, RecordBytes, broadcast, frame, mutated, recorded_frames,
};

fn unicast() -> RecordBytes {
    let me = node_id(1).mac(MacRole::Mesh5);
    let peer = node_id(4).mac(MacRole::Mesh5);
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
    let datagram = record.bytes();
    let transmission = Transmission::parse(&datagram).expect("a record");
    // HT40 MCS 7 of each of 2 streams, then of one.
    let ht40 = |index| Rate::decode(index, (1 << 3) | (1 << 5), Spectrum::Ghz5).expect("HT40");
    let attempts = vec![
        Attempt {
            rate: ht40(15),
            tries: NonZeroU8::new(2).expect("tries"),
            txtime: Duration::from_micros(92),
        },
        Attempt {
            rate: ht40(7),
            tries: NonZeroU8::MIN,
            txtime: Duration::from_micros(132),
        },
    ];
    assert_eq!(
        transmission,
        Transmission {
            start: Duration::from_nanos(5_000_000_123),
            band: Band::Mesh5,
            spectrum: Spectrum::Ghz5,
            transmitter: node_id(1).mac(MacRole::Mesh5),
            outcome: Outcome::Acknowledged,
            attempts: NonEmpty::try_from_vec(attempts).expect("attempts"),
            length: 1500,
            prefix: &record.prefix,
            lost: Lost {
                band: Band::Mesh5,
                records: 3,
            },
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
        let record = RecordBytes { flags, ..unicast() }.bytes();
        let parsed = Transmission::parse(&record).expect("a record");
        assert_eq!(parsed.outcome(), outcome, "flags {flags:#x}");
    }
}

#[test]
fn a_2_4_ghz_record_decodes_its_rates_on_that_band() {
    let record = RecordBytes {
        freq: 2412,
        attempts: vec![(4, 1, 0, 44)],
        ..RecordBytes::new(
            node_id(1).mac(MacRole::Mesh24),
            0,
            frame(QOS_DATA, broadcast(), node_id(1).mac(MacRole::Mesh24), &[]),
            100,
        )
    };
    let datagram = record.bytes();
    let parsed = Transmission::parse(&datagram).expect("a record");
    assert_eq!(parsed.band(), Band::Mesh24);
    assert_eq!(parsed.attempts().first().rate(), Rate::Ofdm(Ofdm::Mbps6));
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one table with a row per way to be no record"
)]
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
            "past 6 GHz's channel 233, hwsim's last",
            with(24, &7116_u32.to_le_bytes()),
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
            "a byte past its bytes",
            [&good[..], &[0]].concat(),
            "record-length",
        ),
        (
            "no attempt",
            RecordBytes {
                attempts: vec![],
                ..unicast()
            }
            .bytes(),
            "record-no-attempt",
        ),
        (
            "HT at 80 MHz",
            RecordBytes {
                attempts: vec![(7, 1, (1 << 3) | (1 << 9), 44)],
                ..unicast()
            }
            .bytes(),
            "record-rate",
        ),
        (
            "HT on 6 GHz",
            RecordBytes {
                freq: 6415,
                attempts: vec![(7, 1, 1 << 3, 44)],
                ..unicast()
            }
            .bytes(),
            "record-rate",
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
#[expect(
    clippy::too_many_lines,
    reason = "one table with a row per way to decide a frame's band"
)]
fn a_frame_counts_on_its_radios_band_its_rules_and_lost_records_go_by_its_frequency() {
    let mesh24 = node_id(1).mac(MacRole::Mesh24);
    let mesh5 = node_id(1).mac(MacRole::Mesh5);
    let eud = node_id(1).mac(MacRole::UsbDevice);
    let other = MacAddress::new([0x0a, 0, 0, 0, 0, 1]);
    // A legacy rate, HT40 MCS 7 and VHT40 MCS 8 on one stream: index and flags.
    let ofdm = (4, 0);
    let ht40 = (7, (1 << 3) | (1 << 5));
    let vht40 = (0x08, (1 << 8) | (1 << 5));
    // The records lost before it are of its frequency's band, as wmediumd counts them: 2.4 GHz
    // or other (`frames.c`).
    for (case, transmitter, freq, (index, flags), band, spectrum, lost) in [
        (
            "mesh5's scan on 6 GHz",
            mesh5,
            6415,
            ofdm,
            Band::Mesh5,
            Spectrum::Ghz6,
            Band::Mesh5,
        ),
        (
            "mesh5's scan on 2.4 GHz",
            mesh5,
            2437,
            ofdm,
            Band::Mesh5,
            Spectrum::Ghz2_4,
            Band::Mesh24,
        ),
        (
            "mesh24's scan on 5 GHz",
            mesh24,
            5180,
            ofdm,
            Band::Mesh24,
            Spectrum::Ghz5,
            Band::Mesh5,
        ),
        (
            "no radio's address on 2.4 GHz",
            other,
            2412,
            ofdm,
            Band::Mesh24,
            Spectrum::Ghz2_4,
            Band::Mesh24,
        ),
        (
            "no radio's address on 5 GHz",
            eud,
            5180,
            ofdm,
            Band::Mesh5,
            Spectrum::Ghz5,
            Band::Mesh5,
        ),
        (
            "HT on 5 GHz's channel 185, hwsim's last",
            mesh5,
            5925,
            ht40,
            Band::Mesh5,
            Spectrum::Ghz5,
            Band::Mesh5,
        ),
        (
            "VHT on 5 GHz's channel 181, hwsim's",
            mesh5,
            5905,
            vht40,
            Band::Mesh5,
            Spectrum::Ghz5,
            Band::Mesh5,
        ),
        (
            "no radio's address on 6 GHz's channel 2, Linux's",
            other,
            5935,
            ofdm,
            Band::Mesh5,
            Spectrum::Ghz6,
            Band::Mesh5,
        ),
        (
            "no radio's address on 5 GHz's channel 184, Linux's 4.9 GHz",
            other,
            4920,
            ofdm,
            Band::Mesh5,
            Spectrum::Ghz5,
            Band::Mesh5,
        ),
    ] {
        let record = RecordBytes {
            freq,
            lost: 3,
            attempts: vec![(index, 1, flags, 0)],
            ..RecordBytes::new(
                transmitter,
                0,
                frame(QOS_DATA, broadcast(), transmitter, &[]),
                100,
            )
        };
        let datagram = record.bytes();
        let parsed = Transmission::parse(&datagram).expect(case);
        assert_eq!(
            (parsed.band(), parsed.spectrum(), parsed.lost()),
            (
                band,
                spectrum,
                Lost {
                    band: lost,
                    records: 3
                }
            ),
            "{case}"
        );
    }
}

#[test]
fn a_record_carries_up_to_a_frames_first_512_bytes() {
    let record = RecordBytes {
        length: 1500,
        prefix: vec![0x88; MAX_PREFIX],
        ..unicast()
    };
    let datagram = record.bytes();
    let parsed = Transmission::parse(&datagram).expect("512 bytes");
    assert_eq!(parsed.prefix().len(), 512);
}

#[test]
fn the_longest_record_has_four_attempts_and_512_bytes_of_its_frame() {
    let longest = RecordBytes {
        attempts: vec![(15, 1, (1 << 3) | (1 << 5), 92); MAX_ATTEMPTS],
        length: 1500,
        prefix: vec![0x88; MAX_PREFIX],
        ..unicast()
    }
    .bytes();
    assert_eq!(longest.len(), MAX_RECORD);
    let parsed = Transmission::parse(&longest).expect("the longest record");
    assert_eq!(parsed.attempts().len(), MAX_ATTEMPTS);
}

/// A record wmediumd would send of each recorded frame: on its band, its length its bytes'.
fn recorded_records() -> Vec<Vec<u8>> {
    recorded_frames()
        .into_iter()
        .map(|prefix| {
            let transmitter = MacAddress::new(prefix[10..16].try_into().expect("an address"));
            let length = u16::try_from(prefix.len()).expect("a short frame");
            RecordBytes {
                attempts: vec![(15, 2, (1 << 3) | (1 << 5), 92), (7, 1, 1 << 3, 132)],
                ..RecordBytes::new(transmitter, 5_000_000_123, prefix, length)
            }
            .bytes()
        })
        .collect()
}

#[test]
fn a_record_cut_anywhere_is_short_of_its_bytes() {
    // Cut in its header, its attempts or its frame's bytes.
    for record in recorded_records().into_iter().chain([unicast().bytes()]) {
        for cut in 0..record.len() {
            assert_eq!(
                Transmission::parse(&record[..cut]),
                Err(RecordError::Short { length: cut }),
                "{cut} of {} bytes",
                record.len()
            );
        }
    }
}

/// What every record parsed holds, whatever it was parsed from.
fn holds_a_frame_that_can_exist(datagram: &[u8]) -> Result<(), TestCaseError> {
    let Ok(parsed) = Transmission::parse(datagram) else {
        return Ok(());
    };
    let carried = parsed.prefix().len();
    prop_assert!(carried <= MAX_PREFIX);
    prop_assert!(u64::try_from(carried).is_ok_and(|carried| carried <= parsed.length()));
    prop_assert!(parsed.attempts().len() <= MAX_ATTEMPTS);
    prop_assert_eq!(
        datagram.len(),
        HEADER
            .saturating_add(ATTEMPT.saturating_mul(parsed.attempts().len()))
            .saturating_add(carried),
        "its length is its header's, its attempts' and its frame bytes'"
    );
    prop_assert!(datagram.ends_with(parsed.prefix()));
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn any_bytes_are_refused_or_a_frame_that_can_exist(
        datagram in prop::collection::vec(any::<u8>(), 0..=MAX_RECORD + 1),
    ) {
        holds_a_frame_that_can_exist(&datagram)?;
    }

    #[test]
    fn a_recorded_frames_record_changed_is_refused_or_a_frame_that_can_exist(
        datagram in mutated(recorded_records(), HEADER + ATTEMPT * MAX_ATTEMPTS),
    ) {
        holds_a_frame_that_can_exist(&datagram)?;
    }
}

#[test]
fn every_recorded_frames_record_parses() {
    for datagram in recorded_records() {
        let parsed = Transmission::parse(&datagram).expect("a record");
        assert_eq!(parsed.attempts().len(), 2);
    }
}
