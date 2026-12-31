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
use super::ports::{FileAction, FileError, Radar, RadarError};
use crate::fs::blocking;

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
    async fn simulate_radar(&mut self, radio: Radio) -> Result<(), RadarError> {
        let path = self.trigger(radio);
        blocking(move || {
            // The file takes a number and ignores it (`DEFINE_DEBUGFS_ATTRIBUTE`, "%llu").
            fs::write(&path, b"1").map_err(|e| FileError::new(FileAction::Write, path, e).into())
        })
        .await
    }
}

#[cfg(test)]
mod tests;
