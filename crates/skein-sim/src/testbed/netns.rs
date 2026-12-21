// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Named network namespaces, made and removed as iproute2's `ip netns add` and `ip netns delete` do
//! (`ip/ipnetns.c`): a file in `/run/netns` with the namespace bind-mounted on it, in a directory
//! that is a shared mount point, so `ip netns exec` and systemd-nspawn
//! (`--network-namespace-path`, ADR-090) find them.
//!
//! The namespace is entered with `unshare` by a thread made for it, which ends once the namespace is
//! mounted: `unshare` changes the calling thread's namespace, and on a pool thread of the runtime it
//! would leave later work in the node's namespace.

use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use nix::mount::{MntFlags, MsFlags, mount, umount2};
use nix::sched::{CloneFlags, unshare};

use super::plan::Netns;
use super::ports::{Namespaces, PortError};

/// Where named namespaces are, as `ip netns` keeps them.
pub const NETNS_DIR: &str = "/run/netns";

/// The calling thread's own network namespace.
const THREAD_NETNS: &str = "/proc/thread-self/ns/net";

/// The file of `netns` in `dir`.
pub(super) fn path(dir: &Path, netns: Netns) -> PathBuf {
    dir.join(netns.to_string())
}

/// The namespaces port: namespace files in a directory, [`NETNS_DIR`] on simhost.
#[derive(Debug, Clone)]
pub struct NetnsFiles {
    dir: PathBuf,
}

impl NetnsFiles {
    /// Namespaces in `dir`.
    #[must_use]
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
        }
    }
}

/// Runs `work` on a thread made for it, which ends with it: `unshare` and `setns` change the calling
/// thread's namespace, and on a thread of the runtime's pools they would leave later work in it
/// (ADR-093). A panic in `work` is the task's, as with [`tokio::task::spawn_blocking`].
pub(super) async fn on_own_thread<T: Send + 'static>(
    name: String,
    work: impl FnOnce() -> Result<T, PortError> + Send + 'static,
) -> Result<T, PortError> {
    tokio::task::spawn_blocking(move || {
        let thread = std::thread::Builder::new()
            .name(name)
            .spawn(work)
            .map_err(|e| PortError::io("starting a thread of its own", e))?;
        // The panic hook has printed the panic; it goes on in the task, which reports it.
        thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
    .await
    .map_err(PortError::Task)?
}

impl Namespaces for NetnsFiles {
    async fn add(&mut self, netns: Netns) -> Result<(), PortError> {
        let dir = self.dir.clone();
        let file = path(&self.dir, netns);
        on_own_thread(format!("netns {netns}"), move || add(&dir, &file)).await
    }

    async fn delete(&mut self, netns: Netns) -> Result<(), PortError> {
        let file = path(&self.dir, netns);
        tokio::task::spawn_blocking(move || delete(&file))
            .await
            .map_err(PortError::Task)?
    }

    async fn list(&mut self) -> Result<Vec<Netns>, PortError> {
        let mut entries = match tokio::fs::read_dir(&self.dir).await {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(PortError::io(format!("listing {}", self.dir.display()), e));
            }
        };
        let mut found = Vec::new();
        while let Some(entry) = entries
            .next_entry()
            .await
            .map_err(|e| PortError::io(format!("listing {}", self.dir.display()), e))?
        {
            if let Some(netns) = entry.file_name().to_str().and_then(Netns::parse) {
                found.push(netns);
            }
        }
        found.sort_unstable();
        Ok(found)
    }
}

/// Makes the namespace `file` in `dir`, on the calling thread, which it leaves in the namespace.
fn add(dir: &Path, file: &Path) -> Result<(), PortError> {
    shared_mount_point(dir)?;
    // Mode 0 and never an existing file, as `ip netns add`.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o000)
        .open(file)
        .map_err(|e| PortError::io(format!("creating {}", file.display()), e))?;
    let entered = unshare(CloneFlags::CLONE_NEWNET).and_then(|()| {
        mount(
            Some(THREAD_NETNS),
            file,
            None::<&str>,
            MsFlags::MS_BIND,
            None::<&str>,
        )
    });
    entered.map_err(|errno| {
        // Nothing is mounted on the file yet, so removing it is all there is to undo.
        if let Err(e) = fs::remove_file(file) {
            tracing::warn!(file = %file.display(), error = %e, "cannot remove a namespace file half made");
        }
        PortError::io(format!("making network namespace {}", file.display()), errno.into())
    })
}

/// Makes `dir` a shared mount point, so a namespace mounted in it is seen by every mount namespace
/// that copied it, and an unmount reaches them all.
fn shared_mount_point(dir: &Path) -> Result<(), PortError> {
    let failed =
        |e: io::Error| PortError::io(format!("making {} a shared mount point", dir.display()), e);
    fs::create_dir_all(dir).map_err(failed)?;
    let share = || {
        mount(
            Some(""),
            dir,
            Some("none"),
            MsFlags::MS_SHARED | MsFlags::MS_REC,
            None::<&str>,
        )
    };
    match share() {
        Ok(()) => Ok(()),
        // Not a mount point yet: bind it on itself, then share it.
        Err(nix::errno::Errno::EINVAL) => mount(
            Some(dir),
            dir,
            Some("none"),
            MsFlags::MS_BIND | MsFlags::MS_REC,
            None::<&str>,
        )
        .and_then(|()| share())
        .map_err(|errno| failed(errno.into())),
        Err(errno) => Err(failed(errno.into())),
    }
}

/// Removes the namespace `file`: unmounted, then deleted. The namespace itself goes once nothing uses
/// it.
fn delete(file: &Path) -> Result<(), PortError> {
    // As `ip netns delete`: a file that is not mounted (a namespace half made) is removed all the
    // same, so the unmount's failure is not one.
    if let Err(errno) = umount2(file, MntFlags::MNT_DETACH) {
        tracing::debug!(file = %file.display(), %errno, "not mounted");
    }
    fs::remove_file(file).map_err(|e| PortError::io(format!("removing {}", file.display()), e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn work_runs_on_a_thread_of_its_own_and_a_panic_there_is_a_failed_task() {
        let (name, thread) = on_own_thread("netns skein-3".to_owned(), || {
            let thread = std::thread::current();
            Ok((thread.name().map(str::to_owned), thread.id()))
        })
        .await
        .expect("ran");
        assert_eq!(name.as_deref(), Some("netns skein-3"));
        assert_ne!(thread, std::thread::current().id());

        let panicked = on_own_thread("netns skein-4".to_owned(), || -> Result<(), PortError> {
            panic!("the namespace's thread panicked")
        })
        .await;
        assert_eq!(panicked.map_err(|e| e.kind()), Err("task"));
    }
}
