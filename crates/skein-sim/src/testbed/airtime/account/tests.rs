// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a frame's airtime, worked out by hand, and of the seconds.

use skein_common::identity::MacRole;

use super::*;
use crate::testbed::airtime::frame::{Body, Kind, classify};
use crate::testbed::airtime::payload;
use crate::testbed::airtime::testing::{
    ACKED, BEACON, PROBE_REQUEST, QOS_DATA, RecordBytes, broadcast, frame,
};

fn node(n: u8) -> NodeId {
    NodeId::new(n).expect("a node ID")
}

/// Skein's basic rates, 6, 12 and 24 Mb/s (04 §4.1).
fn skein() -> BasicRates {
    BasicRates::of_mbps([6, 12, 24]).expect("basic rates")
}

fn cost(datagram: &[u8]) -> (Transmission<'_>, Frame<'_>, Airtime) {
    let transmission = Transmission::parse(datagram).expect("a record");
    let frame = classify(transmission.prefix()).expect("a frame");
    let airtime = airtime(&transmission, frame, &skein());
    (transmission, frame, airtime)
}

const HT40: u16 = (1 << 3) | (1 << 5);

fn unicast(flags: u32, txtimes: [u32; 2]) -> RecordBytes {
    let me = node(1).mac(MacRole::Mesh5);
    RecordBytes {
        flags,
        // HT40 MCS 15 twice, then MCS 7.
        attempts: vec![(15, 2, HT40, txtimes[0]), (7, 1, HT40, txtimes[1])],
        ..RecordBytes::new(
            me,
            0,
            frame(QOS_DATA, node(4).mac(MacRole::Mesh5), me, &[0; 8]),
            1500,
        )
    }
}

#[test]
fn a_frames_airtime_is_each_tries_ppdu_with_its_fcs_and_an_acknowledged_ones_ack() {
    let me = node(1).mac(MacRole::Mesh5);
    let beacon = |freq, index| RecordBytes {
        freq,
        attempts: vec![(index, 1, 0, 0)],
        ..RecordBytes::new(me, 0, frame(BEACON, broadcast(), me, &[0; 12]), 200)
    };
    for (case, record, tries, micros) in [
        // 20 + 4 ⌈(16 + 8 · 204 + 6) / 24⌉; no ACK to a group.
        ("a 200-byte beacon at 6 Mb/s", beacon(5180, 0), 1, 296),
        // + 6 signal extension; 6 Mb/s is 2.4 GHz's fifth rate.
        ("the same on 2.4 GHz", beacon(2412, 4), 1, 302),
        // MCS 15: 40 + 4 ⌈12054 / 1080⌉ = 88, twice; MCS 7: 36 + 4 ⌈12054 / 540⌉ = 128; then
        // SIFS 16 and the ACK at 24 Mb/s (MCS 7's reference, 54, at most): 20 + 4 ⌈134 / 96⌉ = 28.
        (
            "an acknowledged unicast after two retries",
            unicast(ACKED, [88, 128]),
            3,
            348,
        ),
        ("the same, unacknowledged", unicast(0, [88, 128]), 3, 304),
        // MCS 7: 128; then MCS 1 (QPSK 1/2, 108 bits a symbol): 36 + 4 ⌈12054 / 108⌉ = 484; SIFS 16
        // and the ACK at 12 Mb/s, MCS 1's reference rate: 20 + 4 ⌈134 / 48⌉ = 32. The ACK answers the
        // last try.
        (
            "an ACK at the rate of the last try",
            RecordBytes {
                attempts: vec![(7, 1, HT40, 128), (1, 1, HT40, 484)],
                ..unicast(ACKED, [0, 0])
            },
            2,
            660,
        ),
        (
            "a broadcast wmediumd marks acknowledged has no ACK",
            RecordBytes {
                flags: ACKED,
                ..RecordBytes::new(me, 0, frame(QOS_DATA, broadcast(), me, &[0; 8]), 200)
            },
            1,
            296,
        ),
    ] {
        let (_, _, airtime) = cost(&record.bytes());
        assert_eq!(
            (airtime.tries, airtime.time),
            (tries, Duration::from_micros(micros)),
            "{case}"
        );
    }
}

#[test]
fn a_txtime_that_is_not_wmediumds_is_the_first_mismatch() {
    let (_, _, matching) = cost(&unicast(ACKED, [88, 128]).bytes());
    assert_eq!(matching.mismatch, None);
    for (case, txtimes, ours, wmediumd) in [
        ("the last try's", [88, 132], 128, 132),
        ("both tries'", [90, 132], 88, 90),
    ] {
        let (_, _, off) = cost(&unicast(ACKED, txtimes).bytes());
        let mismatch = off.mismatch.expect(case);
        assert_eq!(
            (mismatch.length, mismatch.ours, mismatch.wmediumd),
            (
                1500,
                Duration::from_micros(ours),
                Duration::from_micros(wmediumd)
            ),
            "{case}"
        );
    }
}

/// The run's t = 0 on `CLOCK_MONOTONIC`.
const ZERO: Duration = Duration::from_secs(1000);

/// `at` from t = 0 on `CLOCK_MONOTONIC` (ns).
fn start_ns(at: Duration) -> u64 {
    u64::try_from(ZERO.saturating_add(at).as_nanos()).expect("nanoseconds")
}

/// A beacon of node `n` at `at` from t = 0, with `lost` records lost before it.
fn beacon_at(n: u8, at: Duration, lost: u32) -> RecordBytes {
    let me = node(n).mac(MacRole::Mesh5);
    RecordBytes {
        lost,
        ..RecordBytes::new(
            me,
            start_ns(at),
            frame(BEACON, broadcast(), me, &[0; 12]),
            200,
        )
    }
}

fn add(seconds: &mut Seconds, record: &RecordBytes) {
    let datagram = record.bytes();
    let (_, frame, _) = cost(&datagram);
    add_as(seconds, record, clear_category(frame));
}

/// Counts `record` as `category`.
fn add_as(seconds: &mut Seconds, record: &RecordBytes, category: Category) {
    let datagram = record.bytes();
    let (transmission, _, airtime) = cost(&datagram);
    let node = transmission.transmitter().decode().map(|(n, _)| n);
    seconds.add(&transmission, node, category, airtime);
}

/// The category of a frame in the clear, as the accounting tells it.
fn clear_category(frame: Frame<'_>) -> Category {
    match frame.kind {
        Kind::Known(category) => category,
        Kind::Data(data) => {
            let Body::Clear(plain) = data.body else {
                panic!("a frame in the clear");
            };
            let carried = payload::parse(plain, data.msdus, data.mesh).expect("a plaintext");
            payload::category(carried, data.receiver)
        }
        Kind::Unreadable(e) => panic!("{e}"),
    }
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn a_second_is_written_lag_after_it_ends_with_a_row_for_every_band() {
    let mut seconds = Seconds::new(ZERO);
    add(&mut seconds, &beacon_at(1, ms(500), 0));
    add(&mut seconds, &beacon_at(4, ms(700), 0));
    add(&mut seconds, &beacon_at(1, ms(1200), 0));
    // From before t = 0: not the run's.
    let mut before = beacon_at(1, ms(0), 0);
    before.start_ns = 999_000_000_000;
    add(&mut seconds, &before);
    assert_eq!(
        seconds.ready(ms(2999)),
        [],
        "second 0 ends at 1 s, ready at 3 s"
    );
    let ready = seconds.ready(ms(3000));
    let [(0, second)] = ready.as_slice() else {
        panic!("{ready:?}");
    };
    let beacons = Totals {
        frames: 1,
        tries: 1,
        bytes: 200,
        time: Duration::from_micros(296),
    };
    assert_eq!(
        second.airtime,
        BTreeMap::from([
            ((Band::Mesh5, Some(node(1)), Category::Beacon), beacons),
            ((Band::Mesh5, Some(node(4)), Category::Beacon), beacons),
        ])
    );
    assert_eq!(
        second.channels,
        BTreeMap::from([
            (Band::Mesh24, Channel::default()),
            (
                Band::Mesh5,
                Channel {
                    frames: 2,
                    busy: Duration::from_micros(592),
                    control: Duration::from_micros(592),
                    flood: Duration::ZERO,
                    missed: 0,
                }
            ),
        ])
    );
    // The rest: second 1, with node 1's other beacon.
    let rest = seconds.rest(ms(3000));
    assert_eq!(
        rest.iter()
            .map(|(at, s)| (*at, s.airtime.len()))
            .collect::<Vec<_>>(),
        [(1, 1)]
    );
    assert_eq!(seconds.rest(ms(3000)), []);
}

#[test]
fn lost_records_and_late_frames_count_as_missed_in_the_second_being_written() {
    let mut seconds = Seconds::new(ZERO);
    add(&mut seconds, &beacon_at(1, ms(100), 0));
    assert_eq!(seconds.ready(ms(3000)).len(), 1);
    // Late: second 0 is written. Its band's 2 lost records too.
    add(&mut seconds, &beacon_at(4, ms(900), 2));
    // In time, with 3 lost before it.
    add(&mut seconds, &beacon_at(1, ms(1500), 3));
    let ready = seconds.ready(ms(4000));
    let [(1, second)] = ready.as_slice() else {
        panic!("{ready:?}");
    };
    let mesh5 = second.channels.get(&Band::Mesh5).expect("mesh5");
    assert_eq!((mesh5.frames, mesh5.missed), (1, 1 + 2 + 3));
}

#[test]
fn records_lost_are_missed_on_their_frequencys_band_as_wmediumd_counts_them() {
    // Node 1's probe requests at 100 ms, in time, and at 900 ms, late, each after 3 lost records.
    // A scan keeps its radio's medium; the records lost before it are wmediumd's count of its
    // frequency's band, 2.4 GHz or other (`frames.c`).
    for (case, radio, freq, in_time, late) in [
        (
            "mesh24's scan on 5 GHz",
            MacRole::Mesh24,
            5180,
            [(Band::Mesh24, 1, 0), (Band::Mesh5, 0, 3)],
            [(Band::Mesh24, 0, 1), (Band::Mesh5, 0, 3)],
        ),
        (
            "mesh5's scan on 2.4 GHz",
            MacRole::Mesh5,
            2437,
            [(Band::Mesh24, 0, 3), (Band::Mesh5, 1, 0)],
            [(Band::Mesh24, 0, 3), (Band::Mesh5, 0, 1)],
        ),
        (
            "mesh5's scan on 6 GHz",
            MacRole::Mesh5,
            6415,
            [(Band::Mesh24, 0, 0), (Band::Mesh5, 1, 3)],
            [(Band::Mesh24, 0, 0), (Band::Mesh5, 0, 1 + 3)],
        ),
        (
            "mesh24 on its own band",
            MacRole::Mesh24,
            2412,
            [(Band::Mesh24, 1, 3), (Band::Mesh5, 0, 0)],
            [(Band::Mesh24, 0, 1 + 3), (Band::Mesh5, 0, 0)],
        ),
    ] {
        let me = node(1).mac(radio);
        let probe = |at| RecordBytes {
            freq,
            lost: 3,
            ..RecordBytes::new(
                me,
                start_ns(ms(at)),
                frame(PROBE_REQUEST, broadcast(), me, &[]),
                100,
            )
        };
        let mut seconds = Seconds::new(ZERO);
        add(&mut seconds, &probe(100));
        let ready = seconds.ready(ms(3000));
        let [(0, first)] = ready.as_slice() else {
            panic!("{case}: {ready:?}");
        };
        add(&mut seconds, &probe(900));
        let rest = seconds.rest(ms(3000));
        let [(1, then)] = rest.as_slice() else {
            panic!("{case}: {rest:?}");
        };
        assert_eq!(frames_and_missed(first), in_time, "{case}: in time");
        assert_eq!(frames_and_missed(then), late, "{case}: late");
    }
}

/// Each band's frames and missed in `second`.
fn frames_and_missed(second: &Second) -> Vec<(Band, u64, u64)> {
    second
        .channels
        .iter()
        .map(|(&band, channel)| (band, channel.frames, channel.missed))
        .collect()
}

/// A year (365 days).
const A_YEAR: Duration = Duration::from_hours(365 * 24);

#[test]
fn at_the_stop_a_frame_after_the_second_lag_past_it_is_not_the_runs_and_counts_as_missed() {
    // The run stops at 4.5 s: its last second is 6, which holds 6.5 s, LAG past the stop.
    let stop = ms(4500);
    for (case, at, last, mesh5) in [
        ("before the stop", ms(4400), 4, &[(0, 1, 0), (4, 1, 2)][..]),
        (
            "in the run's last second",
            ms(6999),
            6,
            &[(0, 1, 0), (6, 1, 2)],
        ),
        ("in the second after it", ms(7000), 0, &[(0, 1, 1 + 2)]),
        ("a year ahead", A_YEAR, 0, &[(0, 1, 1 + 2)]),
    ] {
        let mut seconds = Seconds::new(ZERO);
        add(&mut seconds, &beacon_at(1, ms(100), 0));
        add(&mut seconds, &beacon_at(4, at, 2));
        let rest = seconds.rest(stop);
        let written: Vec<u64> = rest.iter().map(|(second, _)| *second).collect();
        assert_eq!(written, (0..=last).collect::<Vec<_>>(), "{case}");
        // Mesh5's frames and missed, in the seconds that have any.
        let counted: Vec<(u64, u64, u64)> = rest
            .iter()
            .map(|(second, s)| (*second, s.channels[&Band::Mesh5]))
            .filter(|(_, mesh5)| *mesh5 != Channel::default())
            .map(|(second, mesh5)| (second, mesh5.frames, mesh5.missed))
            .collect();
        assert_eq!(counted, mesh5, "{case}");
        assert_eq!(seconds.counted(), (0, 0), "{case}: nothing is left");
    }
}

#[test]
fn a_frame_a_year_ahead_counts_as_missed_in_the_first_second_the_stop_writes() {
    let mut seconds = Seconds::new(ZERO);
    add(&mut seconds, &beacon_at(1, ms(100), 0));
    add(&mut seconds, &beacon_at(4, A_YEAR, 2));
    add(&mut seconds, &beacon_at(1, ms(3500), 0));
    assert_eq!(seconds.ready(ms(4000)).len(), 2, "seconds 0 and 1");
    let rest = seconds.rest(ms(4500));
    let written: Vec<(u64, usize, u64, u64)> = rest
        .iter()
        .map(|(second, s)| {
            let mesh5 = s.channels[&Band::Mesh5];
            (*second, s.airtime.len(), mesh5.frames, mesh5.missed)
        })
        .collect();
    // Second 2 is the next to be written, where a late frame counts too; the year ahead has no
    // row of its own.
    assert_eq!(written, [(2, 0, 0, 1 + 2), (3, 1, 1, 0)]);
    assert_eq!(seconds.counted(), (0, 0), "nothing is left");
}

#[test]
fn seconds_without_a_frame_have_their_rows_too() {
    let mut seconds = Seconds::new(ZERO);
    add(&mut seconds, &beacon_at(1, ms(3500), 0));
    let ready = seconds.ready(ms(6000));
    let written: Vec<(u64, usize, usize)> = ready
        .iter()
        .map(|(at, s)| (*at, s.airtime.len(), s.channels.len()))
        .collect();
    assert_eq!(written, [(0, 0, 2), (1, 0, 2), (2, 0, 2), (3, 1, 2)]);
}

/// Records wmediumd sent in the VM test `wmediumd` (2026-12-23, Skein's patch 0006): A's beacon, A's
/// mesh action frame to B, and B's ARP to A in their open HT mesh on channel 11 (2462 MHz), without
/// batman-adv. Recorded as version 1, whose fields version 2 keeps: their version is changed here
/// (`0100` to `0200` after the magic), nothing else.
const RECORDED: [(&str, Category, u64, u64); 3] = [
    (
        "534b46520200380070efbf01050000002a060000000000009e09000006000000c3ffffff027300010024a90001\
         00a900000100000806000080000000ffffffffffff02730001002402730001002400001421480100000000e8\
         0300000000010882040b160c12182403010b05040102000032043048606c2d1afe131bffff00000000000000\
         00000001000000000000000000003d160b0000000000ffff0000000000000000000000000000720a736b6569\
         6e2d6f70656e710701010001000209ff16230170801a400002bf000000000000000000fafffaffff0724f03f\
         0180ffff",
        Category::Beacon,
        1,
        // 169 bytes at 1 Mb/s, long preamble: 192 + 8 · (169 + 4).
        1576,
    ),
    (
        "534b465202003800939384ba05000000ba020000000000009e09000004000000c3ffffff0273000100243b00\
         01003b000001000098020000d0003a0102730002002402730001002402730001002470010d01831f00001f02\
         730001002402000000121300000000000002730002002402000000",
        Category::Management,
        1,
        // 59 bytes at 1 Mb/s: 192 + 8 · 63 = 696; SIFS 10; the ACK at the frame's own DSSS rate,
        // every one mandatory: 192 + 8 · 14 = 304.
        1010,
    ),
    (
        "534b4652020038003a6babba050000005c000000000000009e09000004000000c3ffffff0273000200244a00\
         01004a000b0108003a0000008803000002730001002402730002002402730001002430000273000200240001\
         001f0b000000aaaa0300000008060001080006040001027300020024c0000202000000000000c0000201",
        Category::NonBatman,
        1,
        // 74 bytes at HT20 MCS 11 (two streams of 16-QAM 1/2, 208 bits a symbol): 40 + 4 ⌈646 / 208⌉
        // + 6 = 62; SIFS 10; the ACK at 24 Mb/s (MCS 3's reference rate, a basic one):
        // 20 + 4 ⌈134 / 96⌉ + 6 = 34.
        106,
    ),
];

#[test]
fn the_frames_wmediumd_recorded_cost_the_airtime_worked_out_by_hand() {
    for (hex, category, tries, micros) in RECORDED {
        let datagram: Vec<u8> = hex
            .as_bytes()
            .chunks(2)
            .map(|pair| {
                u8::from_str_radix(std::str::from_utf8(pair).expect("hex"), 16).expect("hex")
            })
            .collect();
        let transmission = Transmission::parse(&datagram).expect("a record");
        let frame = classify(transmission.prefix()).expect("a frame");
        let cost = airtime(&transmission, frame, &skein());
        assert_eq!(
            (clear_category(frame), cost.tries, cost.time, cost.mismatch),
            (category, tries, Duration::from_micros(micros), None),
            "{category}"
        );
    }
}

#[test]
fn each_band_sums_its_control_and_its_floods_beside_its_busy_time() {
    let mut seconds = Seconds::new(ZERO);
    // Node 1's beacon, then the same frame as others: 296 µs each, 200 bytes at 6 Mb/s, no ACK.
    let data = |at: u64| beacon_at(1, ms(at), 0);
    add(&mut seconds, &data(100));
    add_as(&mut seconds, &data(200), Category::Gossip);
    add_as(&mut seconds, &data(300), Category::Flood);
    add_as(&mut seconds, &data(400), Category::Flood);
    add_as(&mut seconds, &data(500), Category::Data);
    add_as(&mut seconds, &data(600), Category::Undecrypted);
    let rest = seconds.rest(ms(1000));
    let [(0, second)] = rest.as_slice() else {
        panic!("{rest:?}");
    };
    let mesh5 = second.channels.get(&Band::Mesh5).expect("mesh5");
    assert_eq!(
        (mesh5.frames, mesh5.busy, mesh5.control, mesh5.flood),
        (
            6,
            Duration::from_micros(6 * 296),
            Duration::from_micros(2 * 296),
            Duration::from_micros(2 * 296)
        )
    );
}
