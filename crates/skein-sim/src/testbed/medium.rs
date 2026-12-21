// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The medium port with wmediumd (ADR-096): the configuration written where simhost's unit reads
//! it, the unit started and stopped over D-Bus (ADR-097), and a connection to wmediumd's wserver
//! socket held while a run holds the medium.
//!
//! The unit's start job ends once wmediumd listens on its socket, which it opens only after it
//! registered with hwsim (`wmediumd.c`, `main`), so radios made afterwards go through it. wmediumd
//! sends nothing unasked, so a read on the held connection returns only when wmediumd closes it:
//! the run learns at once that its medium is gone, without polling.

use std::io;
use std::path::{Path, PathBuf};

use tokio::fs::{self, DirBuilder, OpenOptions};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::UnixStream;
use tokio::task::JoinHandle;
use tracing::{error, warn};

use super::ports::{FileAction, Medium, MediumAlarm, MediumLeftover, MediumWatch, PortError};
use super::systemd::{Systemd, Unit};
use super::wmediumd::WmediumdConfig;

/// Where the unit reads its configuration (`nixosModules.simhost`).
pub const WMEDIUMD_CONFIG: &str = "/run/wmediumd/wmediumd.cfg";
/// wmediumd's wserver socket, fixed when the fork is built (08 §2.3).
pub const WMEDIUMD_SOCKET: &str = "/var/run/wmediumd.sock";

/// The medium port: simhost's wmediumd unit.
#[derive(Debug)]
pub struct Wmediumd {
    systemd: Systemd,
    config: PathBuf,
    socket: PathBuf,
}

impl Wmediumd {
    /// The unit, controlled through `systemd`, reading its configuration at `config` and listening
    /// at `socket`.
    #[must_use]
    pub fn new(systemd: Systemd, config: &Path, socket: &Path) -> Self {
        Self {
            systemd,
            config: config.to_owned(),
            socket: socket.to_owned(),
        }
    }

    /// Starts the unit, then connects to its socket.
    async fn run(&self) -> Result<UnixStream, PortError> {
        self.systemd.start(Unit::Wmediumd).await?;
        UnixStream::connect(&self.socket)
            .await
            .map_err(|e| PortError::file(FileAction::Connect, &self.socket, e))
    }

    /// Stops the unit, then removes its configuration.
    async fn halt(&self) -> Result<(), PortError> {
        self.systemd.stop(Unit::Wmediumd).await?;
        remove_config(&self.config).await.map(|_| ())
    }
}

/// A wmediumd that [`Wmediumd`] started, and the watch of its socket, which ends with it.
#[derive(Debug)]
pub struct StartedWmediumd {
    watcher: Watcher,
}

impl Medium for Wmediumd {
    type Started = StartedWmediumd;

    async fn start(
        &mut self,
        config: &WmediumdConfig,
    ) -> Result<(StartedWmediumd, MediumWatch), PortError> {
        // Under the run lock only a run that was killed can have left it running, and the run
        // removed that one: a running wmediumd has its stations from elsewhere, and is left alone.
        if self.systemd.state(Unit::Wmediumd).await?.is_running() {
            return Err(PortError::AlreadyRunning(Unit::Wmediumd));
        }
        write_config(&self.config, &config.to_string()).await?;
        match self.run().await {
            Ok(stream) => {
                let (alarm, watch) = MediumWatch::new();
                let watcher = Watcher(tokio::spawn(watch_socket(stream, alarm)));
                Ok((StartedWmediumd { watcher }, watch))
            }
            Err(e) => {
                // A start is all or nothing, so one that failed half way is undone here.
                if let Err(undo) = self.halt().await {
                    let undo: &(dyn std::error::Error + 'static) = &undo;
                    error!(
                        error = undo,
                        "cannot undo a start of wmediumd that failed; `skein-sim clean` stops it"
                    );
                }
                Err(e)
            }
        }
    }

    async fn stop(&mut self, started: StartedWmediumd) -> Result<(), PortError> {
        // The watch ends first: the stop is not the medium dying.
        let StartedWmediumd { watcher } = started;
        drop(watcher);
        self.halt().await
    }

    async fn clean(&mut self) -> Result<MediumLeftover, PortError> {
        let running = self.systemd.state(Unit::Wmediumd).await?.is_running();
        if running {
            warn!(unit = %Unit::Wmediumd, "stopping the medium an earlier run left");
            self.systemd.stop(Unit::Wmediumd).await?;
        }
        let configured = remove_config(&self.config).await?;
        Ok(match (running, configured) {
            (true, _) => MediumLeftover::Running,
            (false, true) => MediumLeftover::Configuration,
            (false, false) => MediumLeftover::Nothing,
        })
    }
}

/// The task that watches wmediumd's socket; it ends when this is dropped.
#[derive(Debug)]
struct Watcher(JoinHandle<()>);

impl Drop for Watcher {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Rings `alarm` once wmediumd closes the connection.
async fn watch_socket(mut stream: UnixStream, alarm: MediumAlarm) {
    let mut buffer = [0_u8; 64];
    loop {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            // wmediumd sends nothing unasked; whatever came, the connection lives on.
            Ok(_) => {}
        }
    }
    alarm.ring();
}

/// Writes the configuration readable by root alone, in full or not at all: a new file, removed if
/// it cannot be put in place, renamed over the old one.
async fn write_config(path: &Path, text: &str) -> Result<(), PortError> {
    let failed = |e| PortError::file(FileAction::Write, path, e);
    if let Some(dir) = path.parent() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .await
            .map_err(failed)?;
    }
    let new = staged(path);
    let written = put_in_place(&new, path, text).await;
    if written.is_err()
        && let Err(e) = remove_if_there(&new).await
    {
        let error: &(dyn std::error::Error + 'static) = &e;
        warn!(error, "cannot remove a configuration half written");
    }
    written.map_err(failed)
}

/// Writes `text` to `new`, then renames it to `path`.
async fn put_in_place(new: &Path, path: &Path, text: &str) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(new)
        .await?;
    file.write_all(text.as_bytes()).await?;
    // tokio's file writes in the background; this waits for the write, then for the disk.
    file.sync_all().await?;
    fs::rename(new, path).await
}

/// Where the configuration is written before it is put in place.
fn staged(path: &Path) -> PathBuf {
    path.with_extension("new")
}

/// Removes the configuration, and one a killed run left half written; returns whether there was a
/// configuration.
async fn remove_config(path: &Path) -> Result<bool, PortError> {
    remove_if_there(&staged(path)).await?;
    remove_if_there(path).await
}

/// Removes `file`; returns whether it was there.
async fn remove_if_there(file: &Path) -> Result<bool, PortError> {
    match fs::remove_file(file).await {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(PortError::file(FileAction::Remove, file, e)),
    }
}

#[cfg(test)]
mod tests {
    use std::future;
    use std::os::unix::fs::PermissionsExt as _;
    use std::time::Duration;

    use tokio::sync::oneshot;

    use super::*;

    #[tokio::test]
    async fn the_configuration_is_written_for_root_alone_and_removed_with_a_half_written_one() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("wmediumd/wmediumd.cfg");
        write_config(&path, "ifaces : {};\n")
            .await
            .expect("written");
        assert_eq!(
            std::fs::read_to_string(&path).expect("readable"),
            "ifaces : {};\n"
        );
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(!staged(&path).exists(), "renamed into place");

        // A killed run's half-written configuration goes with the configuration.
        std::fs::write(staged(&path), "ifaces").expect("half written");
        assert!(remove_config(&path).await.expect("removed"));
        assert!(!path.exists() && !staged(&path).exists());
        assert!(!remove_config(&path).await.expect("nothing to remove"));
    }

    #[tokio::test]
    async fn a_configuration_that_cannot_be_put_in_place_leaves_nothing_half_written() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let path = dir.path().join("wmediumd.cfg");
        // A directory that is not empty where the configuration goes: the rename fails, whoever
        // runs the test.
        std::fs::create_dir_all(path.join("taken")).expect("in the way");
        let Err(PortError::File { action, .. }) = write_config(&path, "ifaces : {};\n").await
        else {
            panic!("renamed over a directory");
        };
        assert_eq!(action, FileAction::Write);
        assert!(
            !staged(&path).exists(),
            "the half-written configuration is removed"
        );
    }

    /// A task that runs until aborted, and the receiver that completes once it ended.
    fn task() -> (JoinHandle<()>, oneshot::Receiver<()>) {
        let (ended, receiver) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let _ended = ended;
            future::pending::<()>().await;
        });
        (task, receiver)
    }

    /// Whether the task of `ended` ends within a minute of paused time.
    async fn ends(ended: &mut oneshot::Receiver<()>) -> bool {
        tokio::time::timeout(Duration::from_secs(60), ended)
            .await
            .is_ok()
    }

    #[tokio::test(start_paused = true)]
    async fn the_watch_of_a_started_medium_ends_with_it() {
        let (task, mut ended) = task();
        let started = StartedWmediumd {
            watcher: Watcher(task),
        };
        assert!(
            !ends(&mut ended).await,
            "the watch runs while the medium does"
        );
        drop(started);
        assert!(ends(&mut ended).await, "the watch ended with the medium");
    }
}
