// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The radar port with hwsim's debugfs (08 §2.2, T24): a write to a radio's `dfs_simulate_radar`
//! makes mac80211 report radar on the channel the radio operates on (`hwsim_write_simulate_radar`,
//! `ieee80211_radar_detected`). hwsim has the file only without channel contexts, which simhost's
//! `channels=1` gives (ADR-090).
//!
//! debugfs names a wiphy's directory after its name when it is registered, and keeps it when the
//! radio moves into its node's namespace: the radio's name, `skein-<N>-<band>` (ADR-093).

use std::fs;
use std::path::{Path, PathBuf};

use super::plan::Radio;
use super::ports::{FileAction, PortError, Radar};

/// Where simhost mounts debugfs (systemd's `sys-kernel-debug.mount`).
pub(crate) const DEBUGFS: &str = "/sys/kernel/debug";

/// The radar port: hwsim's debugfs under `root`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HwsimDebugfs {
    root: PathBuf,
}

impl HwsimDebugfs {
    /// hwsim's files in the debugfs mounted at `root`.
    #[must_use]
    pub(crate) fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
        }
    }

    /// The file whose write simulates radar on `radio`.
    fn trigger(&self, radio: Radio) -> PathBuf {
        self.root
            .join("ieee80211")
            .join(radio.to_string())
            .join("hwsim/dfs_simulate_radar")
    }
}

impl Radar for HwsimDebugfs {
    async fn simulate_radar(&mut self, radio: Radio) -> Result<(), PortError> {
        let path = self.trigger(radio);
        tokio::task::spawn_blocking(move || {
            // The file takes a number and ignores it (`DEFINE_DEBUGFS_ATTRIBUTE`, "%llu").
            fs::write(&path, b"1").map_err(|e| PortError::file(FileAction::Write, path, e))
        })
        .await
        .map_err(PortError::Task)?
    }
}

#[cfg(test)]
mod tests {
    use skein_common::identity::NodeId;
    use skein_common::regulatory::Band;

    use super::*;

    #[tokio::test]
    async fn radar_is_written_to_the_radios_own_trigger_and_a_missing_one_is_an_error() {
        let root = tempfile::tempdir().expect("a directory");
        let radio = Radio::new(NodeId::new(4).expect("ID"), Band::Mesh5);
        let dir = root.path().join("ieee80211/skein-4-mesh5/hwsim");
        fs::create_dir_all(&dir).expect("hwsim's directory");
        let trigger = dir.join("dfs_simulate_radar");
        fs::write(&trigger, b"").expect("the trigger");
        let mut debugfs = HwsimDebugfs::new(root.path());
        debugfs.simulate_radar(radio).await.expect("written");
        assert_eq!(fs::read(&trigger).expect("the trigger"), b"1");

        // Node 7 has no radio here, as a radio that does not exist (or hwsim with channel
        // contexts) has no trigger.
        let missing = Radio::new(NodeId::new(7).expect("ID"), Band::Mesh5);
        let failed = debugfs.simulate_radar(missing).await;
        let Err(error @ PortError::File { .. }) = failed else {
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
}
