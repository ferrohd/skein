// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the keys' port: debugfs as mac80211 lays it out.

use std::os::unix::fs::symlink;

use rstest::rstest;
use skein_common::regulatory::Band;
use skein_common::testing::node_id;

use super::*;
use crate::testbed::airtime::testing::installed;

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
    read.sort_by_key(|key| (key.id, key.holder));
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
