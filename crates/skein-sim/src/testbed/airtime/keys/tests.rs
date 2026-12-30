// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the keys: debugfs as mac80211 lays it out, and the frames they open.

use std::os::unix::fs::symlink;

use rstest::rstest;
use skein_common::identity::MacRole;
use skein_common::regulatory::Band;
use skein_common::testing::node_id;

use super::*;
use crate::testbed::airtime::frame::Category;
use crate::testbed::airtime::recorded;
use crate::testbed::airtime::testing::{FakeKeys, installed, recorded_keys};

/// A key's directory as `ieee80211_debugfs_key_add` makes it, with its files' text.
fn key_dir(keys: &Path, n: u32, files: &[(&str, &str)], station: Option<&str>) {
    let dir = keys.join(n.to_string());
    fs::create_dir_all(&dir).expect("the key's directory");
    for (name, text) in files {
        fs::write(dir.join(name), text).expect("a file");
    }
    if let Some(station) = station {
        symlink(
            format!("../../netdev:mesh24/stations/{station}"),
            dir.join("station"),
        )
        .expect("the station's link");
    }
}

#[tokio::test]
async fn a_radios_ccmp_keys_are_read_from_debugfs_and_others_left_out() {
    let root = tempfile::tempdir().expect("a directory");
    let keys = root.path().join("ieee80211/skein-1-mesh24/keys");
    let ccmp = |id: &'static str, key: &'static str| {
        [
            ("algorithm", "00-0f-ac:4\n"),
            ("keyidx", id),
            ("key", key),
            ("tx_spec", "000000000191\n"),
        ]
    };
    // As the probe run listed them: the radio's own group key, its pairwise key with node 4 and
    // node 4's group key; and an IGTK (BIP, 00-0f-ac:6) and a key gone while read, left out.
    key_dir(
        &keys,
        1,
        &ccmp("1\n", "8248149cf7c1846b603645ef975f21ce\n"),
        None,
    );
    key_dir(
        &keys,
        2,
        &ccmp("0\n", "3a4963f5d12a45179f3562ea6144b45b\n"),
        Some("02:73:00:04:00:24"),
    );
    key_dir(
        &keys,
        3,
        &ccmp("1\n", "7c3c3b1a40fff43698fcfbb8711f80b8\n"),
        Some("02:73:00:04:00:24"),
    );
    key_dir(
        &keys,
        12,
        &[
            ("algorithm", "00-0f-ac:6\n"),
            ("keyidx", "4\n"),
            ("key", "00112233445566778899aabbccddeeff\n"),
        ],
        None,
    );
    key_dir(&keys, 13, &[("keyidx", "1\n")], None);
    let debugfs = DebugfsKeys::new(root.path());
    let radio = Radio::new(node_id(1), Band::Mesh24);
    let mut read = debugfs.keys(radio).await.expect("read");
    read.sort_by_key(|key| (key.id, key.peer));
    assert_eq!(
        read,
        [
            installed(
                0,
                Some("02:73:00:04:00:24"),
                "3a4963f5d12a45179f3562ea6144b45b"
            ),
            installed(1, None, "8248149cf7c1846b603645ef975f21ce"),
            installed(
                1,
                Some("02:73:00:04:00:24"),
                "7c3c3b1a40fff43698fcfbb8711f80b8"
            ),
        ]
    );
}

#[test]
fn a_keys_text_is_read_into_its_buffer_without_growing_it() {
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join("key"), "8248149cf7c1846b603645ef975f21ce\n").expect("a file");
    let mut key = Zeroizing::new(String::with_capacity(KEY_TEXT_BYTES));
    read_text(dir.path(), "key", &mut key).expect("read");
    assert_eq!(key.len(), KEY_TEXT_BYTES);
    assert_eq!(
        key.capacity(),
        KEY_TEXT_BYTES,
        "grown, leaving a copy behind"
    );
}

#[rstest]
#[case::a_key_of_15_bytes(
    [("key", "8248149cf7c1846b603645ef975f21\n"), ("keyidx", "1\n")],
    None,
    "keys-key"
)]
#[case::a_key_id_that_is_no_number(
    [("key", "8248149cf7c1846b603645ef975f21ce\n"), ("keyidx", "one\n")],
    None,
    "keys-index"
)]
#[case::a_ccmp_key_with_id_4(
    [("key", "8248149cf7c1846b603645ef975f21ce\n"), ("keyidx", "4\n")],
    None,
    "keys-index"
)]
#[case::a_station_link_to_no_station(
    [("key", "8248149cf7c1846b603645ef975f21ce\n"), ("keyidx", "0\n")],
    Some("lo"),
    "keys-station"
)]
#[tokio::test]
async fn keys_that_debugfs_does_not_hold_as_mac80211_writes_them_are_an_error(
    #[case] files: [(&str, &str); 2],
    #[case] station: Option<&str>,
    #[case] kind: &str,
) {
    let root = tempfile::tempdir().expect("a directory");
    let keys = root.path().join("ieee80211/skein-1-mesh24/keys");
    key_dir(&keys, 1, &[("algorithm", "00-0f-ac:4\n")], station);
    for (name, text) in files {
        fs::write(keys.join("1").join(name), text).expect("a file");
    }
    let refused = DebugfsKeys::new(root.path())
        .keys(Radio::new(node_id(1), Band::Mesh24))
        .await
        .expect_err("refused");
    assert_eq!(refused.kind(), kind, "{refused}");
    assert!(!refused.to_string().contains("8248"), "{refused}");
}

#[tokio::test]
async fn the_keys_of_a_radio_debugfs_does_not_have_cannot_be_read() {
    let root = tempfile::tempdir().expect("a directory");
    let missing = DebugfsKeys::new(root.path())
        .keys(Radio::new(node_id(1), Band::Mesh24))
        .await
        .expect_err("no radio");
    assert_eq!(missing.kind(), "keys-read");
}

#[tokio::test(start_paused = true)]
async fn the_recorded_frames_open_with_their_transmitters_keys_into_their_categories() {
    let fake = recorded_keys();
    let mut ring = KeyRing::new(fake.clone());
    for (case, category, frame) in recorded::FRAMES {
        let prefix = hex::decode(frame).expect("hex");
        let frame = DataFrame::parse(&prefix).expect(case);
        let opened = ring.open(&frame, Instant::now()).await.expect(case);
        assert_eq!(
            payload::category(opened, frame.receiver),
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

fn after(now: Instant, by: Duration) -> Instant {
    now.checked_add(by).expect("a later time")
}

#[rstest]
#[case::a_missing_key_no_read_has_missed(Ended::Keys, Closed::Missing, false, 10, Reread::NewKey)]
#[case::a_missing_key_a_read_has_missed(Ended::Keys, Closed::Missing, true, 10, Reread::Missed)]
#[case::a_missing_key_a_read_missed_99_ms_ago(
    Ended::Keys,
    Closed::Missing,
    true,
    99,
    Reread::Missed
)]
#[case::a_missing_key_a_read_missed_100_ms_ago(
    Ended::Keys,
    Closed::Missing,
    true,
    100,
    Reread::Due
)]
#[case::keys_that_open_nothing_no_read_made_for_them(
    Ended::Keys,
    Closed::Mismatch,
    false,
    10,
    Reread::Replaced
)]
#[case::keys_that_open_nothing_a_read_made_for_them(
    Ended::Keys,
    Closed::Mismatch,
    true,
    10,
    Reread::Mismatch
)]
#[case::keys_that_open_nothing_a_read_made_for_them_99_ms_ago(
    Ended::Keys,
    Closed::Mismatch,
    true,
    99,
    Reread::Mismatch
)]
#[case::keys_that_open_nothing_read_100_ms_ago(
    Ended::Keys,
    Closed::Mismatch,
    true,
    100,
    Reread::Due
)]
#[case::a_missing_key_after_a_failed_read(
    Ended::Failed,
    Closed::Missing,
    false,
    10,
    Reread::Failed
)]
#[case::keys_that_do_not_open_it_after_a_failed_read(
    Ended::Failed,
    Closed::Mismatch,
    false,
    10,
    Reread::Failed
)]
#[case::a_read_that_failed_100_ms_ago(Ended::Failed, Closed::Missing, false, 100, Reread::Due)]
#[tokio::test(start_paused = true)]
async fn a_frame_its_radios_keys_left_closed_reads_them_again_by_why_and_how_long_ago(
    #[case] ended: Ended,
    #[case] why: Closed,
    #[case] marked: bool,
    #[case] millis: u64,
    #[case] expected: Reread,
) {
    let slot = Slot {
        peer: Some(node_id(1).mac(MacRole::Mesh24)),
        id: KeyId::new(0).expect("an ID"),
    };
    let start = Instant::now();
    let mut read = Read::new(start);
    read.ended = ended;
    // Marked: missed, for a missing key; checked, for keys that open nothing.
    if marked {
        read.missed.insert(slot);
        read.checked.insert(slot);
    }
    let reread = read.reread(slot, why, after(start, Duration::from_millis(millis)));
    assert_eq!(reread, expected);
    assert_eq!(
        reread.reads(),
        matches!(expected, Reread::NewKey | Reread::Replaced | Reread::Due),
        "{reread:?}"
    );
}

/// #565: node 4's OGM had its keys read, then its pairwise key with node 1 came, and its first
/// probe to node 1 within 100 ms counted undecrypted.
#[tokio::test(start_paused = true)]
async fn a_new_peerings_key_that_came_just_after_a_read_opens_its_first_frame() {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key()]);
    let mut ring = KeyRing::new(fake.clone());
    let start = Instant::now();
    ring.open(&ogm, start).await.expect("the group key");
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let opened = ring
        .open(&probe, after(start, Duration::from_millis(10)))
        .await
        .expect("read again at once");
    assert_eq!(
        payload::category(opened, probe.receiver),
        Category::ElpProbe
    );
    assert_eq!(fake.reads(), [radio, radio]);
}

#[tokio::test(start_paused = true)]
async fn a_key_still_missing_after_the_read_it_asked_for_waits_100_ms() {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key()]);
    let mut ring = KeyRing::new(fake.clone());
    let start = Instant::now();
    ring.open(&ogm, start).await.expect("the group key");
    let asked_at = after(start, Duration::from_millis(10));
    let failed = ring
        .open(&probe, asked_at)
        .await
        .expect_err("not there yet");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(fake.reads(), [radio, radio]);
    // The key comes now, but its slot was missed: no read before 100 ms.
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let failed = ring
        .open(&probe, after(asked_at, Duration::from_millis(99)))
        .await
        .expect_err("not read again");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(fake.reads(), [radio, radio]);
    ring.open(&probe, after(asked_at, REREAD_AFTER))
        .await
        .expect("read again");
    assert_eq!(fake.reads(), [radio, radio, radio]);
}

/// A peering made again: its key, found once, then missing from a read, is read again at once.
#[tokio::test(start_paused = true)]
async fn a_key_a_read_found_is_read_again_at_once_when_it_is_missing_again() {
    let (probe, radio) = probe();
    let mut to_node_7 = probe.clone();
    to_node_7[4..10].copy_from_slice(&node_id(7).mac(MacRole::Mesh24).octets());
    let to_node_7 = DataFrame::parse(&to_node_7).expect("a frame to node 7");
    let probe = DataFrame::parse(&probe).expect("the probe");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let mut ring = KeyRing::new(fake.clone());
    let start = Instant::now();
    ring.open(&probe, start).await.expect("the pairwise key");
    // The peering with node 1 is gone; a frame to node 7, whose key no read has missed, reads
    // the keys without it.
    fake.set(radio, vec![group_key()]);
    let failed = ring
        .open(&to_node_7, after(start, Duration::from_millis(10)))
        .await
        .expect_err("no key for node 7");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(fake.reads(), [radio, radio]);
    // Made again: the key a read found before is read again at once.
    fake.set(radio, vec![group_key(), pairwise_key()]);
    ring.open(&probe, after(start, Duration::from_millis(20)))
        .await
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
#[tokio::test(start_paused = true)]
async fn a_key_replaced_just_after_a_read_opens_its_first_frame() {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key(), old_pairwise_key()]);
    let mut ring = KeyRing::new(fake.clone());
    let start = Instant::now();
    ring.open(&ogm, start).await.expect("the group key");
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let opened = ring
        .open(&probe, after(start, Duration::from_millis(10)))
        .await
        .expect("read again at once");
    assert_eq!(
        payload::category(opened, probe.receiver),
        Category::ElpProbe
    );
    assert_eq!(fake.reads(), [radio, radio]);
}

#[tokio::test(start_paused = true)]
async fn keys_that_still_open_nothing_after_the_read_made_for_them_wait_100_ms() {
    let (probe, radio) = probe();
    let probe = DataFrame::parse(&probe).expect("the probe");
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key(), old_pairwise_key()]);
    let mut ring = KeyRing::new(fake.clone());
    let start = Instant::now();
    ring.open(&ogm, start).await.expect("the group key");
    let asked_at = after(start, Duration::from_millis(10));
    let failed = ring
        .open(&probe, asked_at)
        .await
        .expect_err("still the old key");
    assert_eq!(failed.kind(), "key-mismatch");
    assert_eq!(fake.reads(), [radio, radio]);
    // The new key comes now, but a read was made for the slot: none before 100 ms.
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let failed = ring
        .open(&probe, after(asked_at, Duration::from_millis(99)))
        .await
        .expect_err("not read again");
    assert_eq!(failed.kind(), "key-mismatch");
    assert_eq!(fake.reads(), [radio, radio]);
    ring.open(&probe, after(asked_at, REREAD_AFTER))
        .await
        .expect("read again");
    assert_eq!(fake.reads(), [radio, radio, radio]);
}

/// A slot whose frame opened, whose key a read made for another slot then found replaced, is read
/// again at once for its next frame, though the last read was under 100 ms before.
#[tokio::test(start_paused = true)]
async fn a_slot_whose_frame_opened_is_read_again_at_once_when_its_key_is_replaced() {
    let (probe, radio) = probe();
    let mut to_node_7 = probe.clone();
    to_node_7[4..10].copy_from_slice(&node_id(7).mac(MacRole::Mesh24).octets());
    let to_node_7 = DataFrame::parse(&to_node_7).expect("a frame to node 7");
    let probe = DataFrame::parse(&probe).expect("the probe");
    let fake = FakeKeys::default();
    fake.set(radio, vec![group_key(), pairwise_key()]);
    let mut ring = KeyRing::new(fake.clone());
    let start = Instant::now();
    ring.open(&probe, start).await.expect("the pairwise key");
    // A frame to node 7 reads the keys while node 1's slot holds a key that no longer opens it.
    fake.set(radio, vec![group_key(), old_pairwise_key()]);
    let failed = ring
        .open(&to_node_7, after(start, Duration::from_millis(10)))
        .await
        .expect_err("no key for node 7");
    assert_eq!(failed.kind(), "key-missing");
    fake.set(radio, vec![group_key(), pairwise_key()]);
    ring.open(&probe, after(start, Duration::from_millis(20)))
        .await
        .expect("read again at once");
    assert_eq!(fake.reads(), [radio, radio, radio]);
}

#[tokio::test(start_paused = true)]
async fn keys_that_no_longer_open_a_radios_frames_are_read_again_at_most_every_100_ms() {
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
    let mut ring = KeyRing::new(fake.clone());
    let start = Instant::now();
    let failed = ring.open(&frame, start).await.expect_err("an old key");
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
    let failed = ring.open(&frame, soon).await.expect_err("not read again");
    assert_eq!(failed.kind(), "key-mismatch");
    assert_eq!(fake.reads(), [radio]);
    let later = after(start, REREAD_AFTER);
    let opened = ring.open(&frame, later).await.expect("read again");
    assert_eq!(
        payload::category(opened, frame.receiver),
        Category::ElpProbe
    );
    assert_eq!(fake.reads(), [radio, radio]);
    // A key that opens it is not read again.
    ring.open(&frame, after(later, Duration::from_secs(5)))
        .await
        .expect("opened");
    assert_eq!(fake.reads(), [radio, radio]);
}

#[tokio::test(start_paused = true)]
async fn a_frame_without_its_key_or_its_radio_or_whose_keys_cannot_be_read_stays_closed() {
    let (prefix, radio) = probe();
    let frame = DataFrame::parse(&prefix).expect("the probe");
    let start = Instant::now();

    // Node 4's group key alone: none for node 1, the probe's receiver.
    let fake = FakeKeys::default();
    fake.set(
        radio,
        vec![installed(1, None, "7c3c3b1a40fff43698fcfbb8711f80b8")],
    );
    let failed = KeyRing::new(fake)
        .open(&frame, start)
        .await
        .expect_err("no key");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(
        failed.to_string(),
        "skein-4-mesh24 has no key KeyId(0) for 02:73:00:01:00:24"
    );

    // A transmitter that is no node's radio.
    let mut foreign = prefix.clone();
    foreign[10..16].copy_from_slice(&[0x0a, 0, 0, 0, 0, 1]);
    let frame_of_no_node = DataFrame::parse(&foreign).expect("a frame");
    let fake = FakeKeys::default();
    let failed = KeyRing::new(fake.clone())
        .open(&frame_of_no_node, start)
        .await
        .expect_err("no radio");
    assert_eq!(failed.kind(), "key-no-radio");
    assert_eq!(fake.reads(), []);

    // Keys that cannot be read: tried again 100 ms later, not before.
    let fake = FakeKeys::default();
    fake.fail(radio);
    let mut ring = KeyRing::new(fake.clone());
    let failed = ring.open(&frame, start).await.expect_err("not read");
    assert_eq!(failed.kind(), "keys-read");
    let failed = ring
        .open(&frame, after(start, Duration::from_millis(50)))
        .await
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
    ring.open(&frame, after(start, REREAD_AFTER))
        .await
        .expect("read again");
    assert_eq!(fake.reads(), [radio, radio]);

    // A later read that fails waits as long: node 4's OGM needs its group key, which the ring has
    // not read.
    let ogm = ogm();
    let ogm = DataFrame::parse(&ogm).expect("the OGM");
    fake.fail(radio);
    let failed_at = after(start, REREAD_AFTER.saturating_mul(3));
    let failed = ring.open(&ogm, failed_at).await.expect_err("not read");
    assert_eq!(failed.kind(), "keys-read");
    let failed = ring
        .open(&ogm, after(failed_at, Duration::from_millis(50)))
        .await
        .expect_err("not read again yet");
    assert_eq!(failed.kind(), "key-missing");
    assert_eq!(fake.reads(), [radio, radio, radio]);
}

#[tokio::test]
async fn a_frame_in_the_clear_needs_no_key() {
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
    let opened = KeyRing::new(fake.clone())
        .open(&frame, Instant::now())
        .await
        .expect("in the clear");
    assert_eq!(payload::category(opened, frame.receiver), Category::Elp);
    assert_eq!(fake.reads(), []);
}
