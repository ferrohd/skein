// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the keys: debugfs as mac80211 lays it out, and the frames they open.

use std::os::unix::fs::symlink;

use skein_common::config::NodeId;
use skein_common::identity::MacRole;
use skein_common::regulatory::Band;

use super::*;
use crate::testbed::airtime::frame::Category;
use crate::testbed::airtime::recorded;
use crate::testbed::airtime::testing::FakeKeys;

fn node(n: u8) -> NodeId {
    NodeId::new(n).expect("a node ID")
}

fn bytes(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).expect("hex"), 16).expect("hex"))
        .collect()
}

fn installed(id: u8, peer: Option<&str>, key: &str) -> InstalledKey {
    InstalledKey {
        id: KeyId::new(id).expect("an ID"),
        peer: peer.map(|peer| peer.parse().expect("a MAC")),
        key: TemporalKey::from_hex(key).expect("a key"),
    }
}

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
    let radio = Radio::new(node(1), Band::Mesh24);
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

#[tokio::test]
async fn keys_that_debugfs_does_not_hold_as_mac80211_writes_them_are_an_error() {
    for (case, files, station, kind) in [
        (
            "a key of 15 bytes",
            [
                ("key", "8248149cf7c1846b603645ef975f21\n"),
                ("keyidx", "1\n"),
            ],
            None,
            "keys-key",
        ),
        (
            "a key ID that is no number",
            [
                ("key", "8248149cf7c1846b603645ef975f21ce\n"),
                ("keyidx", "one\n"),
            ],
            None,
            "keys-index",
        ),
        (
            "a CCMP key with ID 4",
            [
                ("key", "8248149cf7c1846b603645ef975f21ce\n"),
                ("keyidx", "4\n"),
            ],
            None,
            "keys-index",
        ),
        (
            "a station link to no station",
            [
                ("key", "8248149cf7c1846b603645ef975f21ce\n"),
                ("keyidx", "0\n"),
            ],
            Some("lo"),
            "keys-station",
        ),
    ] {
        let root = tempfile::tempdir().expect("a directory");
        let keys = root.path().join("ieee80211/skein-1-mesh24/keys");
        key_dir(&keys, 1, &[("algorithm", "00-0f-ac:4\n")], station);
        for (name, text) in files {
            fs::write(keys.join("1").join(name), text).expect("a file");
        }
        let refused = DebugfsKeys::new(root.path())
            .keys(Radio::new(node(1), Band::Mesh24))
            .await
            .expect_err(case);
        assert_eq!(refused.kind(), kind, "{case}: {refused}");
        assert!(!refused.to_string().contains("8248"), "{case}: {refused}");
    }
    let root = tempfile::tempdir().expect("a directory");
    let missing = DebugfsKeys::new(root.path())
        .keys(Radio::new(node(1), Band::Mesh24))
        .await
        .expect_err("no radio");
    assert_eq!(missing.kind(), "keys-read");
}

/// The keys of the recorded run.
fn recorded_keys() -> FakeKeys {
    let fake = FakeKeys::default();
    for band in [Band::Mesh24, Band::Mesh5] {
        for n in [1, 4] {
            let keys = recorded::KEYS
                .iter()
                .filter(|(of, on, ..)| *of == n && *on == band)
                .map(|&(_, _, id, peer, key)| installed(id, peer, key))
                .collect();
            fake.set(Radio::new(node(n), band), keys);
        }
    }
    fake
}

#[tokio::test(start_paused = true)]
async fn the_recorded_frames_open_with_their_transmitters_keys_into_their_categories() {
    let fake = recorded_keys();
    let mut ring = KeyRing::new(fake.clone());
    for (case, category, hex) in recorded::FRAMES {
        let prefix = bytes(hex);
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
            Radio::new(node(1), Band::Mesh24),
            Radio::new(node(1), Band::Mesh5),
            Radio::new(node(4), Band::Mesh24),
            Radio::new(node(4), Band::Mesh5),
        ]
    );
}

/// The recorded ELP probe node 4 sent node 1 on `mesh24`, and node 4's radio.
fn probe() -> (Vec<u8>, Radio) {
    let (_, _, hex) = recorded::FRAMES
        .iter()
        .find(|(case, ..)| case.starts_with("an ELP probe, mesh24"))
        .expect("the probe");
    (bytes(hex), Radio::new(node(4), Band::Mesh24))
}

fn after(now: Instant, by: Duration) -> Instant {
    now.checked_add(by).expect("a later time")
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
    let (_, _, hex) = recorded::FRAMES
        .iter()
        .find(|(case, ..)| case.starts_with("an OGM2, mesh24"))
        .expect("the OGM");
    let ogm = bytes(hex);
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
    let me = node(1).mac(MacRole::Mesh24);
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
