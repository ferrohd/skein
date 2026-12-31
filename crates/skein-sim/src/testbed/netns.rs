// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Named network namespaces, made and removed as iproute2's `ip netns add` and `ip netns delete` do
//! (`ip/ipnetns.c`): a file in `/run/netns` with the namespace bind-mounted on it, in a directory
//! that is a shared mount point, so `ip netns exec` and systemd-nspawn
//! (`--network-namespace-path`, ADR-090) find them.
//!
//! The namespace is entered with `unshare` by a thread made for it, which ends once the namespace is
//! mounted: `unshare` changes the calling thread's namespace, and on a pool thread of the runtime it
//! would leave later work in the node's namespace. The namespace is then held open as a
//! [`NetnsFd`], which radios and interfaces are moved into, and which only its removal takes.
//! [`NetnsFiles`] is the namespaces port's adapter, so it alone makes one, from the [`NewNetns`]
//! the port gives it.
//!
//! What goes in a namespace names its own ([`InNetns`](super::ports::InNetns)): a radio and a
//! node's part of the testbed the node's, each end of an EUD link its own. The ports take it
//! [`Placed`](super::ports::Placed) with the namespace, paired only once the two agree, so a
//! namespace cannot be given what goes in another. Those types are the port's, beside it in
//! `ports`.
//!
//! Work that needs a socket in a namespace (the flows', the metrics' and the links' sockets) runs
//! the same way, on a thread that enters the namespace with `setns` and ends ([`in_netns`]).

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use nix::mount::{MntFlags, MsFlags, mount, umount2};
use nix::sched::{CloneFlags, setns, unshare};

use super::plan::Netns;
use super::ports::{FileAction, LeftoverNamespaces, Namespaces, NetnsFd, NewNetns, PortError};
use crate::as_dyn_error;
use crate::fs::{blocking, list_names};

/// Where named namespaces are, as `ip netns` keeps them.
pub(crate) const NETNS_DIR: &str = "/run/netns";

/// The calling thread's own network namespace.
const THREAD_NETNS: &str = "/proc/thread-self/ns/net";

/// The file of `netns` in `dir`.
fn path(dir: &Path, netns: Netns) -> PathBuf {
    dir.join(netns.to_string())
}

/// The namespaces port: namespace files in a directory, [`NETNS_DIR`] on simhost.
#[derive(Debug, Clone)]
pub(crate) struct NetnsFiles {
    dir: PathBuf,
}

impl NetnsFiles {
    /// Namespaces in `dir`.
    #[must_use]
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
        }
    }

    /// Unmounts and removes the file of `netns`.
    async fn remove(&self, netns: Netns) -> Result<(), PortError> {
        let file = path(&self.dir, netns);
        blocking(move || delete(&file)).await
    }
}

/// Runs `work` on a thread made for it, which ends with it: `unshare` and `setns` change the calling
/// thread's namespace, and on a thread of the runtime's pools they would leave later work in it
/// (ADR-093). It runs in the current span, so what it logs names the step it is part of. A panic in
/// `work` is that of the [`blocking`] task that waits for the thread.
async fn on_own_thread<T: Send + 'static>(
    name: String,
    work: impl FnOnce() -> Result<T, PortError> + Send + 'static,
) -> Result<T, PortError> {
    let span = tracing::Span::current();
    blocking(move || {
        let thread = std::thread::Builder::new()
            .name(name)
            .spawn(move || span.in_scope(work))
            .map_err(PortError::Thread)?;
        // The panic hook has printed the panic; it goes on in the task, which reports it.
        thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
    .await
}

/// A network namespace as a thread finds it to enter it.
#[derive(Debug, Clone, Copy)]
pub(super) enum Entrance<'a> {
    /// Its file in a directory of named namespaces, `/run/netns` on simhost, opened as `ip netns
    /// exec` opens it.
    Named {
        /// The directory.
        dir: &'a Path,
        /// The namespace.
        netns: Netns,
    },
    /// The descriptor this run holds.
    Held(&'a NetnsFd),
}

impl Entrance<'_> {
    const fn netns(self) -> Netns {
        match self {
            Self::Named { netns, .. } => netns,
            Self::Held(fd) => fd.netns(),
        }
    }
}

/// Runs `work` on a thread of its own ([`on_own_thread`]) that entered the network namespace at
/// `entrance` and the current runtime: a socket `work` makes stays in the namespace, and registers
/// with the runtime's reactor, which runs its connection afterwards.
pub(super) async fn in_netns<T: Send + 'static>(
    entrance: Entrance<'_>,
    work: impl FnOnce() -> Result<T, PortError> + Send + 'static,
) -> Result<T, PortError> {
    let netns = entrance.netns();
    let entered = move |source| PortError::Enter { netns, source };
    // The thread outlives this borrow, so it enters through what it owns: the file's path, or a
    // descriptor of its own.
    let door = match entrance {
        Entrance::Named { dir, netns } => Door::File(path(dir, netns)),
        Entrance::Held(fd) => Door::Fd(fd.as_fd().try_clone_to_owned().map_err(entered)?),
    };
    let runtime = tokio::runtime::Handle::current();
    on_own_thread(format!("netns {netns}"), move || {
        let fd = match door {
            Door::File(path) => OwnedFd::from(File::open(&path).map_err(entered)?),
            Door::Fd(fd) => fd,
        };
        setns(&fd, CloneFlags::CLONE_NEWNET).map_err(|errno| entered(errno.into()))?;
        let _runtime = runtime.enter();
        work()
    })
    .await
}

/// What a thread enters a namespace through.
enum Door {
    File(PathBuf),
    Fd(OwnedFd),
}

impl Namespaces for NetnsFiles {
    async fn make(&mut self, new: NewNetns) -> Result<NetnsFd, PortError> {
        let netns = new.netns();
        let dir = self.dir.clone();
        let file = path(&self.dir, netns);
        let fd = on_own_thread(format!("netns {netns}"), move || add(&dir, &file)).await?;
        Ok(new.held(fd))
    }

    async fn delete(&mut self, held: NetnsFd) -> Result<(), PortError> {
        let netns = held.netns();
        drop(held);
        self.remove(netns).await
    }
}

impl LeftoverNamespaces for NetnsFiles {
    async fn list(&mut self) -> Result<Vec<Netns>, PortError> {
        let dir = self.dir.clone();
        blocking(move || {
            list_names(&dir, Netns::parse).map_err(|e| PortError::file(FileAction::List, &dir, e))
        })
        .await
    }

    async fn delete_leftover(&mut self, netns: Netns) -> Result<(), PortError> {
        self.remove(netns).await
    }
}

/// Makes the namespace `file` in `dir`, on the calling thread, which it leaves in the namespace,
/// and opens it; or makes nothing.
fn add(dir: &Path, file: &Path) -> Result<OwnedFd, PortError> {
    shared_mount_point(dir)?;
    // Mode 0 and never an existing file, as `ip netns add`.
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o000)
        .open(file)
        .map_err(|e| PortError::file(FileAction::Create, file, e))?;
    let entered = unshare(CloneFlags::CLONE_NEWNET).and_then(|()| {
        mount(
            Some(THREAD_NETNS),
            file,
            None::<&str>,
            MsFlags::MS_BIND,
            None::<&str>,
        )
    });
    if let Err(errno) = entered {
        // Nothing is mounted on the file yet, so removing it is all there is to undo.
        if let Err(e) = fs::remove_file(file) {
            tracing::warn!(file = %file.display(), error = %e, "cannot remove a namespace file half made");
        }
        return Err(PortError::file(
            FileAction::MountNamespace,
            file,
            errno.into(),
        ));
    }
    File::open(file).map(OwnedFd::from).map_err(|e| {
        if let Err(undo) = delete(file) {
            tracing::warn!(
                error = as_dyn_error(&undo),
                "cannot remove a namespace that cannot be opened"
            );
        }
        PortError::file(FileAction::Open, file, e)
    })
}

/// Makes `dir` a shared mount point, so a namespace mounted in it is seen by every mount namespace
/// that copied it, and an unmount reaches them all.
fn shared_mount_point(dir: &Path) -> Result<(), PortError> {
    let failed = |action, e: io::Error| PortError::file(action, dir, e);
    fs::create_dir_all(dir).map_err(|e| failed(FileAction::Create, e))?;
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
        .map_err(|errno| failed(FileAction::Share, errno.into())),
        Err(errno) => Err(failed(FileAction::Share, errno.into())),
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
    fs::remove_file(file).map_err(|e| PortError::file(FileAction::Remove, file, e))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use rstest::rstest;
    use skein_common::testing::node_id;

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

    /// An [`Entrance`]'s variant, without what it borrows.
    #[derive(Debug, Clone, Copy)]
    enum EntranceKind {
        /// [`Entrance::Named`].
        Named,
        /// [`Entrance::Held`].
        Held,
    }

    #[rstest]
    // Entering one that can be needs CAP_SYS_ADMIN: the VM tests do (vm-sim-testbed).
    #[case::no_file_in_the_directory(EntranceKind::Named, Netns::Node(node_id(3)))]
    #[case::a_descriptor_that_is_no_namespaces(EntranceKind::Held, Netns::Eud(node_id(4)))]
    #[tokio::test]
    async fn a_namespace_that_cannot_be_entered_is_named_and_the_work_never_runs(
        #[case] kind: EntranceKind,
        #[case] netns: Netns,
    ) {
        let tmp = tempfile::tempdir().expect("a directory");
        let missing = tmp.path().join("netns");
        let fake = NetnsFd::fake(netns);
        let entrance = match kind {
            EntranceKind::Named => Entrance::Named {
                dir: &missing,
                netns,
            },
            EntranceKind::Held => Entrance::Held(&fake),
        };
        let ran = Arc::new(AtomicBool::new(false));
        let worked = Arc::clone(&ran);
        let entered = in_netns(entrance, move || {
            worked.store(true, Ordering::SeqCst);
            Ok(())
        })
        .await;
        assert!(
            matches!(entered, Err(PortError::Enter { netns: n, .. }) if n == netns),
            "{entered:?}"
        );
        assert!(!ran.load(Ordering::SeqCst));
    }
}
