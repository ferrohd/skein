// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the airtime's core: records in; seconds, problems and its status out, without the loop.

use proptest::prelude::*;
use skein_common::identity::{MacAddress, MacRole};
use skein_common::regulatory::Band;
use skein_common::testing::node_id;

use super::*;
use crate::testbed::airtime::ccmp::{KeyId, TemporalKey};
use crate::testbed::airtime::keys::{Holder, ReadReason};
use crate::testbed::airtime::testing::{
    BEACON_TXTIME, FakeKeys, QOS_DATA, RecordBytes, ZERO, at, beacon, core, frame, mutated,
    numbered, recorded_keys, recorded_records,
};
use crate::testbed::airtime::{basic_rates, recorded};

/// When the run stops in these tests: after their frames, all in second 0.
const STOPPED: Duration = Duration::from_secs(1);

/// Hands `core` `datagram` at `now`, as the loop does with frames in the clear.
fn record_clear(core: &mut AirtimeCore, datagram: &[u8], now: Duration) {
    let Recorded::Counted = core.record(datagram, now) else {
        panic!("a frame in the clear needs no keys");
    };
}

/// The seconds a core stopped at [`STOPPED`] hands out: second 0 alone, and its problems.
fn second_0(core: AirtimeCore) -> (Second, Vec<(&'static str, u64)>) {
    let Stopped {
        seconds, problems, ..
    } = core.stop(STOPPED);
    let seconds = numbered(seconds);
    let [(0, second)] = seconds.as_slice() else {
        panic!("second 0 alone: {seconds:?}");
    };
    (second.clone(), problems.counts())
}

/// An acknowledged 100-byte data frame in the clear from `me` to node 4 on 5 GHz at 54 Mb/s, with
/// wmediumd's TXTIME: 20 + 4 ⌈(16 + 800 + 6) / 216⌉ = 36 µs. It carries no mesh frame.
fn data_at_54(me: MacAddress) -> Vec<u8> {
    RecordBytes {
        attempts: vec![(7, 1, 0, 36)],
        ..RecordBytes::new(
            me,
            at(100),
            frame(QOS_DATA, node_id(4).mac(MacRole::Mesh5), me, &[0; 8]),
            100,
        )
    }
    .bytes()
}

#[test]
fn an_ack_goes_at_its_senders_basic_rates_on_its_band_else_at_the_mandatory_ones() {
    let basic = basic_rates([
        (node_id(1), Band::Mesh5, &[6][..]),
        (node_id(1), Band::Mesh24, &[12][..]),
        (node_id(3), Band::Mesh5, &[6][..]),
    ])
    .expect("read");
    let mut core = AirtimeCore::new(basic, ZERO);
    // Node 3's frame from an address of no band's goes on its frequency's band, 5 GHz's.
    for me in [
        node_id(1).mac(MacRole::Mesh5),
        node_id(2).mac(MacRole::Mesh5),
        node_id(3).mac(MacRole::UsbDevice),
    ] {
        record_clear(&mut core, &data_at_54(me), Duration::ZERO);
    }
    let (second, problems) = second_0(core);
    assert_eq!(problems, []);
    // The frame with its FCS, 20 + 4 ⌈(16 + 832 + 6) / 216⌉ = 36, SIFS 16, and the ACK: nodes 1
    // and 3 at 6 Mb/s, their one basic rate on mesh5, 20 + 4 ⌈134 / 24⌉ = 44; node 2, unknown
    // here, at 24 Mb/s, the highest mandatory rate at or below 54: 20 + 4 ⌈134 / 96⌉ = 28.
    for (n, micros) in [(1, 96), (2, 80), (3, 96)] {
        let totals = second.airtime[&(Band::Mesh5, Some(node_id(n)), Category::NonBatman)];
        assert_eq!(totals.time, Duration::from_micros(micros), "node {n}");
    }
}

#[test]
fn the_problems_are_handed_out_by_kind_every_minute_of_ticks_and_those_left_at_the_stop() {
    let mut core = core();
    // A header's 48 bytes without the magic, twice, and the magic alone.
    for datagram in [&[0; 48][..], b"SKFR", &[0; 48]] {
        record_clear(&mut core, datagram, Duration::ZERO);
    }
    for second in 1..PROBLEMS_LOGGED_EVERY {
        let tick = core.tick(Duration::from_secs(second.into()));
        assert_eq!(tick.problems.counts(), [], "tick {second}");
    }
    let tick = core.tick(Duration::from_secs(PROBLEMS_LOGGED_EVERY.into()));
    assert_eq!(
        tick.problems.counts(),
        [("record-magic", 2), ("record-short", 1)]
    );
    // The next minute's.
    let cut_short = RecordBytes::new(node_id(1).mac(MacRole::Mesh5), at(150), vec![0x80, 0], 200);
    record_clear(&mut core, &cut_short.bytes(), Duration::ZERO);
    let tick = core.tick(Duration::from_secs(61));
    assert_eq!(tick.problems.counts(), []);
    let stopped = core.stop(Duration::from_secs(62));
    assert_eq!(stopped.problems.counts(), [("frame-short", 1)]);
    assert_eq!(stopped.status.records, 4);
}

#[test]
fn a_tick_hands_out_the_seconds_that_ended_two_seconds_before_and_the_stop_the_rest() {
    let mut core = core();
    for ms in [100, 1100, 2500] {
        record_clear(&mut core, &beacon(1, ms, BEACON_TXTIME), Duration::ZERO);
    }
    let seconds = |handed: Vec<(RunSecond, Second)>| -> Vec<(u64, usize)> {
        numbered(handed)
            .iter()
            .map(|(at, second)| (*at, second.airtime.len()))
            .collect()
    };
    assert_eq!(seconds(core.tick(Duration::from_millis(2999)).seconds), []);
    assert_eq!(seconds(core.tick(Duration::from_secs(3)).seconds), [(0, 1)]);
    let stopped = core.stop(Duration::from_millis(3500));
    assert_eq!(stopped.problems.counts(), []);
    assert_eq!(seconds(stopped.seconds), [(1, 1), (2, 1)]);
}

/// The record of node 1's recorded ELP on `mesh24` (`recorded`), at `at_ms`, as wmediumd sends it:
/// 76 bytes at 24 Mb/s, 20 + 4 ⌈(16 + 608 + 6) / 96⌉ + 6 = 54 µs.
fn recorded_elp(at_ms: u64) -> Vec<u8> {
    let (_, _, elp) = recorded::FRAMES
        .iter()
        .find(|(case, ..)| case.starts_with("ELP, mesh24"))
        .expect("the ELP");
    let prefix = hex::decode(elp).expect("hex");
    let length = u16::try_from(prefix.len()).expect("a short frame");
    RecordBytes {
        freq: 2462,
        flags: 0,
        attempts: vec![(8, 1, 0, 54)],
        ..RecordBytes::new(node_id(1).mac(MacRole::Mesh24), at(at_ms), prefix, length)
    }
    .bytes()
}

/// Node 1's group key on `mesh24`, ID 1, as recorded.
fn node_1s_group_key() -> InstalledKey {
    recorded::KEYS
        .iter()
        .find(|(n, band, id, peer, _)| {
            *n == 1 && *band == Band::Mesh24 && *id == 1 && peer.is_none()
        })
        .map(|&(_, _, _, _, key)| InstalledKey {
            id: KeyId::new(1).expect("an ID"),
            holder: Holder::Group,
            key: TemporalKey::from_hex(key).expect("a key"),
        })
        .expect("node 1's group key")
}

#[test]
fn a_data_frame_no_key_opens_or_cut_short_counts_undecrypted_and_its_problem_is_kept() {
    let mut core = core();
    let keys = FakeKeys::default();
    let radio = Radio::new(node_id(1), Band::Mesh24);
    let me = node_id(1).mac(MacRole::Mesh24);
    // 100 bytes at 24 Mb/s: 20 + 4 ⌈(16 + 800 + 6) / 96⌉ + 6 = 62 µs.
    let cut_short = RecordBytes {
        freq: 2462,
        attempts: vec![(8, 1, 0, 62)],
        ..RecordBytes::new(
            me,
            at(400),
            vec![
                QOS_DATA, 0x42, 0, 0, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 1, 2,
            ],
            100,
        )
    }
    .bytes();
    // Before the keys: none opens it.
    keys.record(&mut core, &recorded_elp(100), Duration::from_millis(100));
    keys.record(&mut core, &cut_short, Duration::from_millis(150));
    keys.set(radio, vec![node_1s_group_key()]);
    // Read again past 100 ms: it opens.
    keys.record(&mut core, &recorded_elp(500), Duration::from_millis(500));
    assert_eq!(keys.reads(), [radio, radio]);
    let status = core.status();
    let (second, problems) = second_0(core);
    assert_eq!(problems, [("data-short", 1), ("key-missing", 1)]);
    let frames: Vec<(Category, u64)> = second
        .airtime
        .iter()
        .map(|((_, _, category), totals)| (*category, totals.frames))
        .collect();
    assert_eq!(frames, [(Category::Elp, 1), (Category::Undecrypted, 2)]);
    assert_eq!(
        (status.records, status.rereads.to_string()),
        (3, "first:1,due:1".to_owned())
    );
}

#[test]
fn a_record_whose_keys_are_read_first_waits_for_the_answer_and_says_whose_and_why() {
    let datagram = recorded_elp(100);
    let mut core = core();
    let Recorded::Read(pending) = core.record(&datagram, Duration::from_millis(100)) else {
        panic!("its keys are read first");
    };
    assert_eq!(
        (pending.request().radio(), pending.request().reason()),
        (Radio::new(node_id(1), Band::Mesh24), ReadReason::First)
    );
    // Nothing counted before the answer.
    assert_eq!(core.status().records, 1);
    core.answer(
        pending,
        Ok(vec![node_1s_group_key()]),
        Duration::from_millis(100),
    );
    let (second, problems) = second_0(core);
    assert_eq!(problems, []);
    assert_eq!(
        second.airtime.keys().collect::<Vec<_>>(),
        [&(Band::Mesh24, Some(node_id(1)), Category::Elp)]
    );
}

#[test]
fn every_recorded_frames_record_is_accounted_in_its_category_and_its_txtime_is_wmediumds() {
    for (datagram, &(case, category, _)) in recorded_records().iter().zip(&recorded::FRAMES) {
        let mut core = core();
        recorded_keys().record(&mut core, datagram, Duration::ZERO);
        let (second, problems) = second_0(core);
        // No TXTIME other than wmediumd's, each worked out by hand (`testing::RECORDED_TXTIMES`).
        assert_eq!(problems, [], "{case}");
        let categories: Vec<Category> = second.airtime.keys().map(|&(.., c)| c).collect();
        assert_eq!(categories, [category], "{case}");
    }
}

/// Hands a core `datagram` as the loop does, with the recorded keys: its seconds and problems.
fn with_recorded_keys(datagram: &[u8]) -> (Seconds, Vec<&'static str>) {
    let mut core = core();
    recorded_keys().record(&mut core, datagram, Duration::ZERO);
    let kinds = core
        .problems
        .counts()
        .iter()
        .map(|&(kind, _)| kind)
        .collect();
    (core.seconds, kinds)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn a_recorded_frames_record_changed_is_counted_once_as_a_frame_or_a_problem(
        datagram in mutated(recorded_records(), 48 + 2 * 8 + 40),
    ) {
        let (seconds, kinds) = with_recorded_keys(&datagram);
        let counted = seconds.counted();
        let Ok(transmission) = Transmission::parse(&datagram) else {
            prop_assert_eq!(counted, (0, 0), "a datagram that is no record: {:?}", kinds);
            return Ok(());
        };
        let lost = u64::from(transmission.lost().records);
        if frame::classify(transmission.prefix()).is_err() {
            prop_assert_eq!(counted, (0, lost.saturating_add(1)), "a frame cut short");
            prop_assert_eq!(kinds, ["frame-short"]);
        } else if transmission.start() < ZERO {
            prop_assert_eq!(counted, (0, 0), "a frame before the run");
        } else {
            prop_assert_eq!(counted, (1, lost), "a frame: {:?}", kinds);
        }
    }
}
