// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the radar port's writes to hwsim's debugfs.

use skein_common::radio::Band;
use skein_common::testing::node_id;

use super::*;

#[tokio::test]
async fn radar_is_written_to_the_radios_own_trigger_and_a_missing_one_is_an_error() {
    let root = tempfile::tempdir().expect("a directory");
    let radio = Radio::new(node_id(4), Band::Mesh5);
    let dir = root.path().join("ieee80211/skein-4-mesh5/hwsim");
    fs::create_dir_all(&dir).expect("hwsim's directory");
    let trigger = dir.join("dfs_simulate_radar");
    fs::write(&trigger, b"").expect("the trigger");
    let mut debugfs = HwsimDebugfs::new(root.path());
    debugfs.simulate_radar(radio).await.expect("written");
    assert_eq!(fs::read(&trigger).expect("the trigger"), b"1");

    // Node 7 has no radio here, as a radio that does not exist (or hwsim with channel
    // contexts) has no trigger.
    let missing = Radio::new(node_id(7), Band::Mesh5);
    let failed = debugfs.simulate_radar(missing).await;
    let Err(error @ RadarError::File(_)) = failed else {
        panic!("no trigger: {failed:?}");
    };
    assert_eq!(
        error.to_string(),
        format!(
            "writing {}/ieee80211/skein-7-mesh5/hwsim/dfs_simulate_radar",
            root.path().display()
        )
    );
}
