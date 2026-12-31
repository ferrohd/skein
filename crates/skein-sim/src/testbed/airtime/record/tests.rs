// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of wmediumd's records.

use proptest::prelude::*;
use rstest::rstest;
use skein_common::identity::{MacAddress, MacRole};
use skein_common::testing::node_id;

use super::*;
use crate::testbed::airtime::phy::Spectrum;
use crate::testbed::airtime::testing::{
    ACKED, NO_ACK, QOS_DATA, RecordBytes, broadcast, frame, mesh24, mutated, recorded_frames,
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
            sender: Sender::Radio(Radio::new(node_id(1), Band::Mesh5)),
            outcome: Outcome::Acknowledged,
            attempts: NonEmpty::try_from_vec(attempts).expect("attempts"),
            length: Octets::new(1500),
            prefix: &record.prefix,
            lost: Lost {
                band: Band::Mesh5,
                records: 3,
            },
        }
    );
}

#[rstest]
#[case::acknowledged(ACKED, Outcome::Acknowledged)]
#[case::unacknowledged(0, Outcome::Unacknowledged)]
#[case::no_ack(NO_ACK, Outcome::NoAck)]
#[case::no_ack_though_acknowledged(NO_ACK | ACKED, Outcome::NoAck)]
fn the_outcome_is_what_the_flags_say(#[case] flags: u32, #[case] outcome: Outcome) {
    let record = RecordBytes { flags, ..unicast() }.bytes();
    let parsed = Transmission::parse(&record).expect("a record");
    assert_eq!(parsed.outcome(), outcome);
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
    let rate = parsed.attempts().first().rate();
    assert_eq!(
        (rate.to_string(), rate.spectrum()),
        ("6 Mb/s OFDM".to_owned(), Spectrum::Ghz2_4)
    );
}

/// [`unicast`]'s record with `bytes` from `at` on.
fn with(at: usize, bytes: &[u8]) -> Vec<u8> {
    let mut changed = unicast().bytes();
    changed[at..][..bytes.len()].copy_from_slice(bytes);
    changed
}

#[rstest]
#[case::shorter_than_a_header(unicast().bytes()[..47].to_vec(), "record-short")]
#[case::another_magic(with(0, b"SKFX"), "record-magic")]
#[case::version_1_256_bytes_at_most(with(4, &1_u16.to_le_bytes()), "record-version")]
#[case::a_header_for_one_attempt_with_two(with(6, &56_u16.to_le_bytes()), "record-header")]
#[case::five_attempts(with(44, &[5]), "record-header")]
#[case::on_3_ghz(with(24, &3000_u32.to_le_bytes()), "record-frequency")]
#[case::past_6_ghzs_channel_233_hwsims_last(with(24, &7116_u32.to_le_bytes()), "record-frequency")]
#[case::a_rate_past_5_ghzs(
    RecordBytes {
        attempts: vec![(8, 1, 0, 44)],
        ..unicast()
    }
    .bytes(),
    "record-rate"
)]
#[case::no_try(
    RecordBytes {
        attempts: vec![(0, 0, 0, 44)],
        ..unicast()
    }
    .bytes(),
    "record-no-try"
)]
#[case::more_bytes_than_the_frame_has(
    RecordBytes {
        length: 10,
        ..unicast()
    }
    .bytes(),
    "record-prefix"
)]
#[case::cut_short_of_its_bytes(
    {
        let good = unicast().bytes();
        good[..good.len().saturating_sub(1)].to_vec()
    },
    "record-short"
)]
#[case::a_byte_past_its_bytes([&unicast().bytes()[..], &[0]].concat(), "record-length")]
#[case::no_attempt(
    RecordBytes {
        attempts: vec![],
        ..unicast()
    }
    .bytes(),
    "record-no-attempt"
)]
#[case::ht_at_80_mhz(
    RecordBytes {
        attempts: vec![(7, 1, (1 << 3) | (1 << 9), 44)],
        ..unicast()
    }
    .bytes(),
    "record-rate"
)]
#[case::ht_on_6_ghz(
    RecordBytes {
        freq: 6415,
        attempts: vec![(7, 1, 1 << 3, 44)],
        ..unicast()
    }
    .bytes(),
    "record-rate"
)]
#[case::with_513_bytes_of_a_longer_frame(
    RecordBytes {
        length: 1500,
        prefix: vec![0; MAX_PREFIX + 1],
        ..unicast()
    }
    .bytes(),
    "record-prefix"
)]
fn a_datagram_that_is_no_record_of_a_frame_is_refused(
    #[case] datagram: Vec<u8>,
    #[case] kind: &str,
) {
    let refused = Transmission::parse(&datagram).expect_err("refused");
    assert_eq!(refused.kind(), kind, "{refused}");
}

/// An address of no radio.
const OTHER: MacAddress = MacAddress::new([0x0a, 0, 0, 0, 0, 1]);

/// A legacy rate: index and flags.
const OFDM: (i8, u16) = (4, 0);
/// HT40 MCS 7: index and flags.
const HT40_MCS7: (i8, u16) = (7, (1 << 3) | (1 << 5));
/// VHT40 MCS 8 on one stream: index and flags.
const VHT40_MCS8: (i8, u16) = (0x08, (1 << 8) | (1 << 5));

// The records lost before it are of its frequency's band, as wmediumd counts them: 2.4 GHz
// or other (`frames.c`).
#[rstest]
#[case::mesh5s_scan_on_6_ghz(
    node_id(1).mac(MacRole::Mesh5),
    6415,
    OFDM,
    Band::Mesh5,
    Spectrum::Ghz6,
    Band::Mesh5
)]
#[case::mesh5s_scan_on_2_4_ghz(
    node_id(1).mac(MacRole::Mesh5),
    2437,
    OFDM,
    Band::Mesh5,
    Spectrum::Ghz2_4,
    Band::Mesh24
)]
#[case::mesh24s_scan_on_5_ghz(mesh24(1), 5180, OFDM, Band::Mesh24, Spectrum::Ghz5, Band::Mesh5)]
#[case::no_radios_address_on_2_4_ghz(
    OTHER,
    2412,
    OFDM,
    Band::Mesh24,
    Spectrum::Ghz2_4,
    Band::Mesh24
)]
#[case::no_radios_address_on_5_ghz(
    node_id(1).mac(MacRole::UsbDevice),
    5180,
    OFDM,
    Band::Mesh5,
    Spectrum::Ghz5,
    Band::Mesh5
)]
#[case::ht_on_5_ghzs_channel_185_hwsims_last(
    node_id(1).mac(MacRole::Mesh5),
    5925,
    HT40_MCS7,
    Band::Mesh5,
    Spectrum::Ghz5,
    Band::Mesh5
)]
#[case::vht_on_5_ghzs_channel_181_hwsims(
    node_id(1).mac(MacRole::Mesh5),
    5905,
    VHT40_MCS8,
    Band::Mesh5,
    Spectrum::Ghz5,
    Band::Mesh5
)]
#[case::no_radios_address_on_6_ghzs_channel_2_linuxs(
    OTHER,
    5935,
    OFDM,
    Band::Mesh5,
    Spectrum::Ghz6,
    Band::Mesh5
)]
#[case::no_radios_address_on_5_ghzs_channel_184_linuxs_4_9_ghz(
    OTHER,
    4920,
    OFDM,
    Band::Mesh5,
    Spectrum::Ghz5,
    Band::Mesh5
)]
fn a_frame_counts_on_its_radios_band_its_rules_and_lost_records_go_by_its_frequency(
    #[case] transmitter: MacAddress,
    #[case] freq: u32,
    #[case] rate: (i8, u16),
    #[case] band: Band,
    #[case] spectrum: Spectrum,
    #[case] lost: Band,
) {
    let (index, flags) = rate;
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
    let parsed = Transmission::parse(&datagram).expect("a record");
    assert_eq!(
        (
            parsed.band(),
            parsed.attempts().first().rate().spectrum(),
            parsed.lost()
        ),
        (
            band,
            spectrum,
            Lost {
                band: lost,
                records: 3
            }
        )
    );
}

#[rstest]
#[case::a_radio(
    mesh24(1),
    Sender::Radio(Radio::new(node_id(1), Band::Mesh24)),
    Some(node_id(1))
)]
#[case::a_nodes_address_of_no_band(
    node_id(1).mac(MacRole::UsbDevice),
    Sender::Node(node_id(1)),
    Some(node_id(1))
)]
#[case::no_nodes_address(OTHER, Sender::Other, None)]
fn a_records_transmitter_is_decoded_once_into_who_sent_the_frame(
    #[case] transmitter: MacAddress,
    #[case] sender: Sender,
    #[case] node: Option<NodeId>,
) {
    let record = RecordBytes {
        freq: 2412,
        attempts: vec![(4, 1, 0, 44)],
        ..RecordBytes::new(
            transmitter,
            0,
            frame(QOS_DATA, broadcast(), transmitter, &[]),
            100,
        )
    };
    let datagram = record.bytes();
    let parsed = Transmission::parse(&datagram).expect("a record");
    assert_eq!((parsed.sender(), parsed.sender().node()), (sender, node));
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
    prop_assert!(u64::try_from(carried).is_ok_and(|carried| carried <= parsed.length().get()));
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
