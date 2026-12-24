// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The medium port with wmediumd (ADR-096): the configuration written where simhost's unit reads
//! it, the unit started and stopped over D-Bus (ADR-097), and a connection to wmediumd's wserver
//! socket held while a run holds the medium. A second connection sets the links' SNRs (ADR-105):
//! the first stays idle, so a read on it can only be wmediumd closing it.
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

use super::ports::{
    Air, FileAction, LeftoverMedium, Medium, MediumAlarm, MediumLeftover, MediumWatch, PortError,
};
use super::systemd::{Unit, Units};
use super::wmediumd::WmediumdConfig;
use super::wserver::{SnrUpdate, Wserver};

/// Where the unit reads its configuration (`nixosModules.simhost`).
pub(crate) const WMEDIUMD_CONFIG: &str = "/run/wmediumd/wmediumd.cfg";
/// wmediumd's wserver socket, fixed when the fork is built (08 §2.3).
pub(crate) const WMEDIUMD_SOCKET: &str = "/var/run/wmediumd.sock";

/// The medium port: simhost's wmediumd unit, controlled through `U`.
#[derive(Debug)]
pub(crate) struct Wmediumd<U> {
    units: U,
    config: PathBuf,
    socket: PathBuf,
}

impl<U: Units + Sync> Wmediumd<U> {
    /// The unit, controlled through `units`, reading its configuration at `config` and listening
    /// at `socket`.
    #[must_use]
    pub(crate) fn new(units: U, config: &Path, socket: &Path) -> Self {
        Self {
            units,
            config: config.to_owned(),
            socket: socket.to_owned(),
        }
    }

    /// Starts the unit, then connects to its socket twice: to watch it, and to set links.
    async fn run(&self) -> Result<(UnixStream, Wserver), PortError> {
        self.units.start(Unit::Wmediumd).await?;
        let watched = UnixStream::connect(&self.socket)
            .await
            .map_err(|e| PortError::file(FileAction::Connect, &self.socket, e))?;
        Ok((watched, Wserver::connect(&self.socket).await?))
    }

    /// Stops the unit, then removes its configuration.
    async fn halt(&self) -> Result<(), PortError> {
        self.units.stop(Unit::Wmediumd).await?;
        remove_config(&self.config).await.map(|_| ())
    }
}

/// A wmediumd that [`Wmediumd`] started, the watch of its socket, which ends with it, and the
/// connection that sets its links.
#[derive(Debug)]
pub(crate) struct StartedWmediumd {
    watcher: Watcher,
    wserver: Wserver,
}

impl Air for StartedWmediumd {
    async fn set(&mut self, updates: &[SnrUpdate]) -> Result<(), PortError> {
        Ok(self.wserver.send(updates).await?)
    }
}

impl<U: Units + Send + Sync> Medium for Wmediumd<U> {
    type Started = StartedWmediumd;

    async fn start(
        &mut self,
        config: &WmediumdConfig,
    ) -> Result<(StartedWmediumd, MediumWatch), PortError> {
        // Under the run lock only a run that was killed can have left it running, and the run
        // removed that one: a running wmediumd has its stations from elsewhere, and is left alone.
        if self.units.state(Unit::Wmediumd).await?.is_running() {
            return Err(PortError::AlreadyRunning(Unit::Wmediumd));
        }
        write_config(&self.config, &config.to_string()).await?;
        match self.run().await {
            Ok((stream, wserver)) => {
                let (alarm, watch) = MediumWatch::new();
                let watcher = Watcher(tokio::spawn(watch_socket(stream, alarm)));
                Ok((StartedWmediumd { watcher, wserver }, watch))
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
        let StartedWmediumd { watcher, wserver } = started;
        drop(watcher);
        drop(wserver);
        self.halt().await
    }
}

impl<U: Units + Send + Sync> LeftoverMedium for Wmediumd<U> {
    async fn clean(&mut self) -> Result<MediumLeftover, PortError> {
        let running = self.units.state(Unit::Wmediumd).await?.is_running();
        if running {
            warn!(unit = %Unit::Wmediumd, "stopping the medium an earlier run left");
            self.units.stop(Unit::Wmediumd).await?;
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
mod tests;
