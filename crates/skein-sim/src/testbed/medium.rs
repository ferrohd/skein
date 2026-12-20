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
    watcher: Option<JoinHandle<()>>,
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
            watcher: None,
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
        self.watcher = Some(tokio::spawn(watch_socket(stream, alarm)));
        Ok(watch)
    }

    async fn stop(&mut self) -> Result<(), PortError> {
        if let Some(watcher) = self.watcher.take() {
            watcher.abort();
        }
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

/// Writes the configuration readable by root alone, in full or not at all: a new file renamed over
/// the old one.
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
    let new = path.with_extension("new");
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)
        .await
        .map_err(failed)?;
    file.write_all(text.as_bytes()).await.map_err(failed)?;
    file.sync_all().await.map_err(failed)?;
    fs::rename(&new, path).await.map_err(failed)
}

/// Removes the configuration; returns whether there was one.
async fn remove_config(path: &Path) -> Result<bool, PortError> {
    match fs::remove_file(path).await {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(PortError::io(format!("removing {}", path.display()), e)),
    }
}
