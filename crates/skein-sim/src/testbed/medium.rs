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
use tracing::warn;

use super::ports::{Medium, MediumAlarm, MediumWatch, PortError};
use super::systemd::Systemd;
use super::wmediumd::WmediumdConfig;

/// simhost's wmediumd unit (`nixosModules.simhost`).
pub const WMEDIUMD_UNIT: &str = "wmediumd.service";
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
    watcher: Watcher,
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
            watcher: Watcher::default(),
        }
    }
}

impl Medium for Wmediumd {
    async fn start(&mut self, config: &WmediumdConfig) -> Result<MediumWatch, PortError> {
        // Under the run lock only a run that was killed can have left it running, and the run
        // removed that one: a running wmediumd has its stations from elsewhere.
        if self.systemd.state(WMEDIUMD_UNIT).await?.is_running() {
            return Err(PortError::AlreadyRunning(WMEDIUMD_UNIT));
        }
        write_config(&self.config, &config.to_string()).await?;
        self.systemd.start(WMEDIUMD_UNIT).await?;
        let stream = UnixStream::connect(&self.socket)
            .await
            .map_err(|e| PortError::io(format!("connecting to {}", self.socket.display()), e))?;
        let (alarm, watch) = MediumWatch::new();
        self.watcher
            .replace(tokio::spawn(watch_socket(stream, alarm)));
        Ok(watch)
    }

    async fn stop(&mut self) -> Result<(), PortError> {
        self.watcher.stop();
        self.systemd.stop(WMEDIUMD_UNIT).await?;
        remove_config(&self.config).await.map(|_| ())
    }

    async fn clean(&mut self) -> Result<bool, PortError> {
        let running = self.systemd.state(WMEDIUMD_UNIT).await?.is_running();
        if running {
            warn!(
                unit = WMEDIUMD_UNIT,
                "stopping the medium an earlier run left"
            );
            self.systemd.stop(WMEDIUMD_UNIT).await?;
        }
        let removed = remove_config(&self.config).await?;
        Ok(running || removed)
    }
}

/// The task that watches wmediumd's socket: at most one, and none once the port is gone.
#[derive(Debug, Default)]
struct Watcher(Option<JoinHandle<()>>);

impl Watcher {
    /// Watches with `task`, ending the watch before it.
    fn replace(&mut self, task: JoinHandle<()>) {
        if let Some(old) = self.0.replace(task) {
            old.abort();
        }
    }

    /// Ends the watch, if there is one.
    fn stop(&mut self) {
        if let Some(task) = self.0.take() {
            task.abort();
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop();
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
    let failed = |e| PortError::io(format!("writing {}", path.display()), e);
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
        Err(e) => Err(PortError::io(format!("removing {}", file.display()), e)),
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
        let Err(PortError::Io { what, .. }) = write_config(&path, "ifaces : {};\n").await else {
            panic!("renamed over a directory");
        };
        assert!(what.starts_with("writing"), "{what}");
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
    async fn a_new_watch_ends_the_one_before_and_a_dropped_port_ends_its_watch() {
        let mut watcher = Watcher::default();
        let (first, mut first_ended) = task();
        watcher.replace(first);
        let (second, mut second_ended) = task();
        watcher.replace(second);
        assert!(ends(&mut first_ended).await, "the watch before ended");
        assert!(!ends(&mut second_ended).await, "the new watch runs");
        drop(watcher);
        assert!(
            ends(&mut second_ended).await,
            "a dropped port's watch ended"
        );
    }
}
