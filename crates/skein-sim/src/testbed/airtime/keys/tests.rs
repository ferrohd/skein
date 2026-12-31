// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the keys: the frames they open, and when the ring asks for them to be read.

use std::convert::Infallible;

use rstest::rstest;
use skein_common::identity::MacRole;
use skein_common::regulatory::Band;
use skein_common::testing::node_id;

use skein_common::name::assert_text_forms;

use super::*;
use crate::testbed::airtime::frame::Category;
use crate::testbed::airtime::recorded;
use crate::testbed::airtime::testing::{FakeKeys, installed, recorded_keys};

#[test]
fn the_recorded_frames_open_with_their_transmitters_keys_into_their_categories() {
    let fake = recorded_keys();
    let mut ring = KeyRing::default();
    for (case, category, frame) in recorded::FRAMES {
        let prefix = hex::decode(frame).expect("hex");
        let frame = DataFrame::parse(&prefix).expect(case);
        let opened = fake.open(&mut ring, &frame, START).expect(case);
        assert_eq!(
            payload::category(opened, Addressing::of(frame.receiver)),
            category,
            "{case}"
        );
    }
    // Each radio's keys were read once, when its first frame came.
    let mut reads = fake.reads();
    reads.sort();
    assert_eq!(
        reads,
        [
            Radio::new(node_id(1), Band::Mesh24),
            Radio::new(node_id(1), Band::Mesh5),
            Radio::new(node_id(4), Band::Mesh24),
            Radio::new(node_id(4), Band::Mesh5),
        ]
    );
}

/// The recorded ELP probe node 4 sent node 1 on `mesh24`, and node 4's radio.
fn probe() -> (Vec<u8>, Radio) {
    let (_, _, frame) = recorded::FRAMES
        .iter()
        .find(|(case, ..)| case.starts_with("an ELP probe, mesh24"))
        .expect("the probe");
    (
        hex::decode(frame).expect("hex"),
        Radio::new(node_id(4), Band::Mesh24),
    )
}

/// The recorded OGM2 node 4 sent its group on `mesh24`, under its group key.
fn ogm() -> Vec<u8> {
    let (_, _, ogm) = recorded::FRAMES
        .iter()
        .find(|(case, ..)| case.starts_with("an OGM2, mesh24"))
        .expect("the OGM");
    hex::decode(ogm).expect("hex")
}

/// Node 4's group key on `mesh24`, which opens its OGM.
fn group_key() -> InstalledKey {
    installed(1, None, "7c3c3b1a40fff43698fcfbb8711f80b8")
}

/// Node 4's pairwise key with node 1 on `mesh24`, which opens its probe.
fn pairwise_key() -> InstalledKey {
    installed(
        0,
        Some("02:73:00:01:00:24"),
        "3a4963f5d12a45179f3562ea6144b45b",
    )
}

/// When a test's first frame comes, in the run's time.
const START: Duration = Duration::from_secs(1);

fn after(now: Duration, by: Duration) -> Duration {
    now.checked_add(by).expect("a later time")
}

#[rstest]
#[case::a_missing_key_no_read_has_missed(
    Ended::Keys,
    Closed::Missing,
    false,
    10,
    Reread::Now(ReadReason::NewKey)
)]
#[case::a_missing_key_a_read_has_missed(
    Ended::Keys,
    Closed::Missing,
    true,
    10,
    Reread::Not(HoldReason::Missed)
)]
#[case::a_missing_key_a_read_missed_99_ms_ago(
    Ended::Keys,
    Closed::Missing,
    true,
    99,
    Reread::Not(HoldReason::Missed)
)]
#[case::a_missing_key_a_read_missed_100_ms_ago(
    Ended::Keys,
    Closed::Missing,
    true,
    100,
    Reread::Now(ReadReason::Due)
)]
#[case::keys_that_open_nothing_no_read_made_for_them(
    Ended::Keys,
    Closed::Mismatch,
    false,
    10,
    Reread::Now(ReadReason::Replaced)
)]
#[case::keys_that_open_nothing_a_read_made_for_them(
    Ended::Keys,
    Closed::Mismatch,
    true,
    10,
    Reread::Not(HoldReason::Mismatch)
)]
#[case::keys_that_open_nothing_a_read_made_for_them_99_ms_ago(
    Ended::Keys,
    Closed::Mismatch,
    true,
    99,
    Reread::Not(HoldReason::Mismatch)
)]
#[case::keys_that_open_nothing_read_100_ms_ago(
    Ended::Keys,
    Closed::Mismatch,
    true,
    100,
    Reread::Now(ReadReason::Due)
)]
#[case::a_missing_key_after_a_failed_read(
    Ended::Failed,
    Closed::Missing,
    false,
    10,
    Reread::Not(HoldReason::Failed)
)]
#[case::keys_that_do_not_open_it_after_a_failed_read(
    Ended::Failed,
    Closed::Mismatch,
    false,
    10,
    Reread::Not(HoldReason::Failed)
)]
#[case::a_read_that_failed_100_ms_ago(
    Ended::Failed,
    Closed::Missing,
    false,
    100,
    Reread::Now(ReadReason::Due)
)]
#[test]
fn a_frame_its_radios_keys_left_closed_reads_them_again_by_why_and_how_long_ago(
    #[case] ended: Ended,
    #[case] why: Closed,
    #[case] marked: bool,
    #[case] millis: u64,
    #[case] expected: Reread,
) {
    let slot = Slot {
        holder: Holder::Station(node_id(1).mac(MacRole::Mesh24)),
        id: KeyId::new(0).expect("an ID"),
    };
    let start = START;
    let mut read = Read::new(start);
    read.ended = ended;
    // Marked: missed, for a missing key; checked, for keys that open nothing.
    if marked {
        read.missed.insert(slot);
        read.checked.insert(slot);
    }
    let reread = read.reread(slot, why, after(start, Duration::from_millis(millis)));
    assert_eq!(reread, expected);
}

/// #565: node 4's OGM had its keys read, then its pairwise key with node 1 came, and its first
/// probe to node 1 within 100 ms counted undecrypted.
#[test]
fn a_new_peerings_key_that_came_just_after_a_read_opens_its_first_frame() {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key()]);
    let mut ring = KeyRing::default();
    let start = START;
    fake.open(&mut ring, &ogm, start).expect("the group key");
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let opened = fake
        .open(&mut ring, &probe, after(start, Duration::from_millis(10)))
        .expect("read again at once");
    assert_eq!(
        payload::category(opened, Addressing::of(probe.receiver)),
        Category::ElpProbe
    );
    assert_eq!(fake.reads(), [radio, radio]);
}

#[test]
fn a_key_still_missing_after_the_read_it_asked_for_waits_100_ms() {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key()]);
    let mut ring = KeyRing::default();
    let start = START;
    fake.open(&mut ring, &ogm, start).expect("the group key");
    let asked_at = after(start, Duration::from_millis(10));
    let failed = fake
        .open(&mut ring, &probe, asked_at)
        .expect_err("not there yet");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(fake.reads(), [radio, radio]);
    // The key comes now, but its slot was missed: no read before 100 ms.
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let failed = fake
        .open(
            &mut ring,
            &probe,
            after(asked_at, Duration::from_millis(99)),
        )
        .expect_err("not read again");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(fake.reads(), [radio, radio]);
    fake.open(&mut ring, &probe, after(asked_at, REREAD_AFTER))
        .expect("read again");
    assert_eq!(fake.reads(), [radio, radio, radio]);
}

/// A peering made again: its key, found once, then missing from a read, is read again at once.
#[test]
fn a_key_a_read_found_is_read_again_at_once_when_it_is_missing_again() {
    let (probe, radio) = probe();
    let mut to_node_7 = probe.clone();
    to_node_7[4..10].copy_from_slice(&node_id(7).mac(MacRole::Mesh24).octets());
    let to_node_7 = DataFrame::parse(&to_node_7).expect("a frame to node 7");
    let probe = DataFrame::parse(&probe).expect("the probe");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let mut ring = KeyRing::default();
    let start = START;
    fake.open(&mut ring, &probe, start)
        .expect("the pairwise key");
    // The peering with node 1 is gone; a frame to node 7, whose key no read has missed, reads
    // the keys without it.
    fake.set(radio, vec![group_key()]);
    let failed = fake
        .open(
            &mut ring,
            &to_node_7,
            after(start, Duration::from_millis(10)),
        )
        .expect_err("no key for node 7");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(fake.reads(), [radio, radio]);
    // Made again: the key a read found before is read again at once.
    fake.set(radio, vec![group_key(), pairwise_key()]);
    fake.open(&mut ring, &probe, after(start, Duration::from_millis(20)))
        .expect("read again at once");
    assert_eq!(fake.reads(), [radio, radio, radio]);
}

/// Node 4's pairwise key with node 1 before a peering made again, which no longer opens its probe.
fn old_pairwise_key() -> InstalledKey {
    installed(
        0,
        Some("02:73:00:01:00:24"),
        "00000000000000000000000000000001",
    )
}

/// #612: node 4's keys were read for another frame while its old pairwise key with node 1 was
/// still there; a peering made again took it out and put a new one in, whose first frame comes
/// within 100 ms.
#[test]
fn a_key_replaced_just_after_a_read_opens_its_first_frame() {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key(), old_pairwise_key()]);
    let mut ring = KeyRing::default();
    let start = START;
    fake.open(&mut ring, &ogm, start).expect("the group key");
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let opened = fake
        .open(&mut ring, &probe, after(start, Duration::from_millis(10)))
        .expect("read again at once");
    assert_eq!(
        payload::category(opened, Addressing::of(probe.receiver)),
        Category::ElpProbe
    );
    assert_eq!(fake.reads(), [radio, radio]);
}

#[test]
fn keys_that_still_open_nothing_after_the_read_made_for_them_wait_100_ms() {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key(), old_pairwise_key()]);
    let mut ring = KeyRing::default();
    let start = START;
    fake.open(&mut ring, &ogm, start).expect("the group key");
    let asked_at = after(start, Duration::from_millis(10));
    let failed = fake
        .open(&mut ring, &probe, asked_at)
        .expect_err("still the old key");
    assert_eq!(failed.kind(), "key-mismatch");
    assert_eq!(fake.reads(), [radio, radio]);
    // The new key comes now, but a read was made for the slot: none before 100 ms.
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let failed = fake
        .open(
            &mut ring,
            &probe,
            after(asked_at, Duration::from_millis(99)),
        )
        .expect_err("not read again");
    assert_eq!(failed.kind(), "key-mismatch");
    assert_eq!(fake.reads(), [radio, radio]);
    fake.open(&mut ring, &probe, after(asked_at, REREAD_AFTER))
        .expect("read again");
    assert_eq!(fake.reads(), [radio, radio, radio]);
}

/// A slot whose frame opened, whose key a read made for another slot then found replaced, is read
/// again at once for its next frame, though the last read was under 100 ms before.
#[test]
fn a_slot_whose_frame_opened_is_read_again_at_once_when_its_key_is_replaced() {
    let (probe, radio) = probe();
    let mut to_node_7 = probe.clone();
    to_node_7[4..10].copy_from_slice(&node_id(7).mac(MacRole::Mesh24).octets());
    let to_node_7 = DataFrame::parse(&to_node_7).expect("a frame to node 7");
    let probe = DataFrame::parse(&probe).expect("the probe");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let mut ring = KeyRing::default();
    let start = START;
    fake.open(&mut ring, &probe, start)
        .expect("the pairwise key");
    // A frame to node 7 reads the keys while node 1's slot holds a key that no longer opens it.
    fake.set(radio, vec![group_key(), old_pairwise_key()]);
    let failed = fake
        .open(
            &mut ring,
            &to_node_7,
            after(start, Duration::from_millis(10)),
        )
        .expect_err("no key for node 7");
    assert_eq!(failed.kind(), "key-missing");
    fake.set(radio, vec![group_key(), pairwise_key()]);
    fake.open(&mut ring, &probe, after(start, Duration::from_millis(20)))
        .expect("read again at once");
    assert_eq!(fake.reads(), [radio, radio, radio]);
}

#[test]
fn keys_that_no_longer_open_a_radios_frames_are_read_again_at_most_every_100_ms() {
    let (prefix, radio) = probe();
    let frame = DataFrame::parse(&prefix).expect("the probe");
    let fake = FakeKeys::default();
    // Before the peering: node 4's old pairwise key with node 1.
    fake.set(
        radio,
        vec![installed(
            0,
            Some("02:73:00:01:00:24"),
            "00000000000000000000000000000001",
        )],
    );
    let mut ring = KeyRing::default();
    let start = START;
    let failed = fake.open(&mut ring, &frame, start).expect_err("an old key");
    assert_eq!(failed.kind(), "key-mismatch");
    // The new peering's key; within 100 ms of the read, the old key is still tried alone.
    fake.set(
        radio,
        vec![installed(
            0,
            Some("02:73:00:01:00:24"),
            "3a4963f5d12a45179f3562ea6144b45b",
        )],
    );
    let soon = after(start, Duration::from_millis(99));
    let failed = fake
        .open(&mut ring, &frame, soon)
        .expect_err("not read again");
    assert_eq!(failed.kind(), "key-mismatch");
    assert_eq!(fake.reads(), [radio]);
    let later = after(start, REREAD_AFTER);
    let opened = fake.open(&mut ring, &frame, later).expect("read again");
    assert_eq!(
        payload::category(opened, Addressing::of(frame.receiver)),
        Category::ElpProbe
    );
    assert_eq!(fake.reads(), [radio, radio]);
    // A key that opens it is not read again.
    fake.open(&mut ring, &frame, after(later, Duration::from_secs(5)))
        .expect("opened");
    assert_eq!(fake.reads(), [radio, radio]);
}

#[test]
fn a_frame_without_its_key_or_its_radio_or_whose_keys_cannot_be_read_stays_closed() {
    let (prefix, radio) = probe();
    let frame = DataFrame::parse(&prefix).expect("the probe");
    let start = START;

    // Node 4's group key alone: none for node 1, the probe's receiver.
    let fake = FakeKeys::default();
    fake.set(
        radio,
        vec![installed(1, None, "7c3c3b1a40fff43698fcfbb8711f80b8")],
    );
    let failed = fake
        .open(&mut KeyRing::default(), &frame, start)
        .expect_err("no key");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(
        failed.to_string(),
        "skein-4-mesh24 has no key with ID 0 for 02:73:00:01:00:24"
    );

    // A transmitter that is no node's radio.
    let mut foreign = prefix.clone();
    foreign[10..16].copy_from_slice(&[0x0a, 0, 0, 0, 0, 1]);
    let frame_of_no_node = DataFrame::parse(&foreign).expect("a frame");
    let fake = FakeKeys::default();
    let failed = fake
        .open(&mut KeyRing::default(), &frame_of_no_node, start)
        .expect_err("no radio");
    assert_eq!(failed.kind(), "key-no-radio");
    assert_eq!(fake.reads(), []);

    // Keys that cannot be read: tried again 100 ms later, not before.
    let fake = FakeKeys::default();
    fake.fail(radio);
    let mut ring = KeyRing::default();
    let failed = fake.open(&mut ring, &frame, start).expect_err("not read");
    assert_eq!(failed.kind(), "keys-read");
    let failed = fake
        .open(&mut ring, &frame, after(start, Duration::from_millis(50)))
        .expect_err("no keys yet");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(fake.reads(), [radio]);
    fake.set(
        radio,
        vec![installed(
            0,
            Some("02:73:00:01:00:24"),
            "3a4963f5d12a45179f3562ea6144b45b",
        )],
    );
    fake.open(&mut ring, &frame, after(start, REREAD_AFTER))
        .expect("read again");
    assert_eq!(fake.reads(), [radio, radio]);

    // A later read that fails waits as long: node 4's OGM needs its group key, which the ring has
    // not read.
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    fake.fail(radio);
    let failed_at = after(start, REREAD_AFTER.saturating_mul(3));
    let failed = fake.open(&mut ring, &ogm, failed_at).expect_err("not read");
    assert_eq!(failed.kind(), "keys-read");
    let failed = fake
        .open(&mut ring, &ogm, after(failed_at, Duration::from_millis(50)))
        .expect_err("not read again yet");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(fake.reads(), [radio, radio, radio]);
}

#[test]
fn a_frame_in_the_clear_needs_no_key() {
    let me = node_id(1).mac(MacRole::Mesh24);
    let mut frame = vec![0x88, 0x02, 0, 0];
    frame.extend(MacAddress::new([0xff; 6]).octets());
    frame.extend(me.octets());
    frame.extend(me.octets());
    frame.extend([0, 0]);
    // QoS Control with Mesh Control Present; Mesh Control; LLC/SNAP and batman-adv; an ELP.
    frame.extend([
        0, 1, 0, 0x1f, 1, 0, 0, 0, 0xaa, 0xaa, 0x03, 0, 0, 0, 0x43, 0x05, 0x03, 15,
    ]);
    let frame = DataFrame::parse(&frame).expect("a frame");
    let fake = FakeKeys::default();
    let opened = fake
        .open(&mut KeyRing::default(), &frame, START)
        .expect("in the clear");
    assert_eq!(
        payload::category(opened, Addressing::of(frame.receiver)),
        Category::Elp
    );
    assert_eq!(fake.reads(), []);
}

/// The probe's slot among node 4's keys: its pairwise key with node 1, Key ID 0.
fn probe_slot() -> Slot {
    Slot {
        holder: Holder::Station(node_id(1).mac(MacRole::Mesh24)),
        id: KeyId::new(0).expect("an ID"),
    }
}

/// A read of the probe's radio at [`START`]: how it ended, the keys it found, and whether it
/// marked the probe's slot (missed, if they leave its key missing; checked, if not).
fn last_read(ended: Ended, keys: Vec<InstalledKey>, marked: bool) -> Read {
    let mut read = Read::new(START);
    read.ended = ended;
    let missing = !keys.iter().any(|key| probe_slot().holds(key));
    read.keys = keys;
    match (marked, missing) {
        (false, _) => {}
        (true, true) => {
            read.missed.insert(probe_slot());
        }
        (true, false) => {
            read.checked.insert(probe_slot());
        }
    }
    read
}

/// A ring whose keys of `radio` leave the probe closed for a reason it decides as `reread`; when
/// the probe comes, and why it stays closed under those keys.
fn leaving_closed(radio: Radio, reread: Reread) -> (KeyRing, Duration, Closed) {
    let old = || vec![group_key(), old_pairwise_key()];
    let (read, millis, why) = match reread {
        Reread::Now(ReadReason::First) => (None, 10, Closed::Missing),
        Reread::Now(ReadReason::NewKey) => (
            Some(last_read(Ended::Keys, vec![group_key()], false)),
            10,
            Closed::Missing,
        ),
        Reread::Now(ReadReason::Replaced) => (
            Some(last_read(Ended::Keys, old(), false)),
            10,
            Closed::Mismatch,
        ),
        Reread::Now(ReadReason::Due) => (
            Some(last_read(Ended::Keys, vec![group_key()], true)),
            100,
            Closed::Missing,
        ),
        Reread::Not(HoldReason::Failed) => (
            Some(last_read(Ended::Failed, Vec::new(), false)),
            10,
            Closed::Missing,
        ),
        Reread::Not(HoldReason::Missed) => (
            Some(last_read(Ended::Keys, vec![group_key()], true)),
            10,
            Closed::Missing,
        ),
        Reread::Not(HoldReason::Mismatch) => (
            Some(last_read(Ended::Keys, old(), true)),
            10,
            Closed::Mismatch,
        ),
    };
    let ring = KeyRing {
        radios: read.into_iter().map(|read| (radio, read)).collect(),
        rereads: Rereads::default(),
    };
    (ring, after(START, Duration::from_millis(millis)), why)
}

/// What a ring does with a frame its keys as read leave closed.
#[derive(Debug, Clone, Copy)]
enum Expected {
    /// It asks for its transmitter's keys to be read.
    Read,
    /// It leaves it closed, with this label.
    Closed(&'static str),
}

#[rstest]
#[case::first(Reread::Now(ReadReason::First), Expected::Read)]
#[case::new_key(Reread::Now(ReadReason::NewKey), Expected::Read)]
#[case::replaced(Reread::Now(ReadReason::Replaced), Expected::Read)]
#[case::due(Reread::Now(ReadReason::Due), Expected::Read)]
#[case::failed(Reread::Not(HoldReason::Failed), Expected::Closed("key-missing"))]
#[case::missed(Reread::Not(HoldReason::Missed), Expected::Closed("key-missing"))]
#[case::mismatch(Reread::Not(HoldReason::Mismatch), Expected::Closed("key-mismatch"))]
fn a_frame_its_keys_leave_closed_asks_for_a_read_of_its_radio_only_when_they_are_read_again(
    #[case] reread: Reread,
    #[case] expected: Expected,
) {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let (mut ring, now, why) = leaving_closed(radio, reread);
    assert_eq!(
        ring.reread(radio, probe_slot(), why, now),
        reread,
        "the case's keys"
    );
    match (ring.open(Sender::Radio(radio), &probe, now), expected) {
        (Opening::Read(request), Expected::Read) => {
            assert_eq!(request.radio(), radio);
            assert_eq!(request.frame.slot, probe_slot());
            assert_eq!(
                Reread::Now(request.reason()),
                reread,
                "the request's reason"
            );
        }
        (Opening::Decided(Decided::Closed(unopened)), Expected::Closed(kind)) => {
            assert_eq!(unopened.kind(), kind, "{unopened}");
        }
        (opening, expected) => panic!("{opening:?}, not {expected:?}"),
    }
}

/// A frame as a test expects its ring to decide it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// Opened.
    Opened,
    /// Closed, with this label.
    Closed(&'static str),
    /// Not yet: its transmitter's keys are read first.
    Read,
}

impl Outcome {
    fn of(opening: &Opening<'_>) -> Self {
        match opening {
            Opening::Decided(Decided::Opened(_)) => Self::Opened,
            Opening::Decided(Decided::Closed(unopened)) => Self::Closed(unopened.kind()),
            Opening::Read(_) => Self::Read,
        }
    }
}

#[rstest]
#[case::no_keys(Vec::new(), Outcome::Closed("key-missing"))]
#[case::keys_that_open_nothing(vec![group_key(), old_pairwise_key()], Outcome::Closed("key-mismatch"))]
#[case::its_key(vec![group_key(), pairwise_key()], Outcome::Opened)]
fn the_keys_a_frames_read_found_decide_it_and_the_slots_next_frames_until_100_ms_later(
    #[values(
        Reread::Now(ReadReason::First),
        Reread::Now(ReadReason::NewKey),
        Reread::Now(ReadReason::Replaced),
        Reread::Now(ReadReason::Due)
    )]
    reread: Reread,
    #[case] found: Vec<InstalledKey>,
    #[case] expected: Outcome,
) {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let (mut ring, now, _) = leaving_closed(radio, reread);
    let Opening::Read(request) = ring.open(Sender::Radio(radio), &probe, now) else {
        panic!("{reread:?} reads");
    };
    let decided = ring
        .answer(request, Ok::<_, Infallible>(found), now)
        .unwrap_or_else(|never| match never {});
    assert_eq!(Outcome::of(&Opening::Decided(decided)), expected);
    // The answer's marks: the slot's next frame within 100 ms reads nothing (ADR-165 item 2,
    // ADR-169 item 2); one closed at 100 ms reads again.
    let soon = ring.open(
        Sender::Radio(radio),
        &probe,
        after(now, Duration::from_millis(99)),
    );
    assert_eq!(Outcome::of(&soon), expected, "{soon:?}");
    let later = ring.open(Sender::Radio(radio), &probe, after(now, REREAD_AFTER));
    let again = match expected {
        Outcome::Opened => Outcome::Opened,
        Outcome::Closed(_) | Outcome::Read => Outcome::Read,
    };
    assert_eq!(Outcome::of(&later), again, "{later:?}");
}

#[rstest]
fn a_frame_whose_read_failed_stays_closed_with_its_error_and_its_slot_reads_again_100_ms_later(
    #[values(
        Reread::Now(ReadReason::First),
        Reread::Now(ReadReason::NewKey),
        Reread::Now(ReadReason::Replaced),
        Reread::Now(ReadReason::Due)
    )]
    reread: Reread,
) {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let (mut ring, now, why) = leaving_closed(radio, reread);
    let Opening::Read(request) = ring.open(Sender::Radio(radio), &probe, now) else {
        panic!("{reread:?} reads");
    };
    let failed = ring
        .answer(
            request,
            Err::<Vec<InstalledKey>, _>("the keys are gone"),
            now,
        )
        .expect_err("failed");
    assert_eq!(failed, "the keys are gone");
    // The keys as read before stay, and close the slot's next frame as before.
    let before = match why {
        Closed::Missing => "key-missing",
        Closed::Mismatch => "key-mismatch",
    };
    let soon = ring.open(
        Sender::Radio(radio),
        &probe,
        after(now, Duration::from_millis(99)),
    );
    assert_eq!(Outcome::of(&soon), Outcome::Closed(before), "{soon:?}");
    let later = ring.open(Sender::Radio(radio), &probe, after(now, REREAD_AFTER));
    assert_eq!(Outcome::of(&later), Outcome::Read, "{later:?}");
}

#[test]
fn the_ring_counts_each_decision_to_read_a_radios_keys_again_by_its_reason() {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key()]);
    let mut ring = KeyRing::default();
    assert_eq!(ring.rereads().to_string(), "none");
    fake.open(&mut ring, &ogm, START).expect("the group key");
    // Opened by the keys as read: no decision.
    fake.open(&mut ring, &ogm, START).expect("the group key");
    let asked_at = after(START, Duration::from_millis(10));
    fake.open(&mut ring, &probe, asked_at)
        .expect_err("not there yet");
    fake.open(
        &mut ring,
        &probe,
        after(asked_at, Duration::from_millis(99)),
    )
    .expect_err("not read again");
    fake.open(&mut ring, &probe, after(asked_at, REREAD_AFTER))
        .expect_err("still not there");
    assert_eq!(fake.reads(), [radio, radio, radio]);
    assert_eq!(
        ring.rereads().to_string(),
        "first:1,new-key:1,due:1,missed:1"
    );
}

#[test]
fn each_reason_to_read_a_radios_keys_again_or_not_has_its_text_form() {
    assert_text_forms::<ReadReason>(&["first", "new-key", "replaced", "due"]);
    assert_text_forms::<HoldReason>(&["failed", "missed", "mismatch"]);
}
