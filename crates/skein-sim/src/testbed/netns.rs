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
//!
//! What goes in a namespace names its own ([`InNetns`]): a radio and a node's part of the testbed
//! the node's, each end of an EUD link its own. The ports take it [`Placed`] with the namespace,
//! paired only once the two agree, so a namespace cannot be given what goes in another.
//!
//! Work that needs a socket in a namespace (the flows', the metrics' and the links' sockets) runs
//! the same way, on a thread that enters the namespace with `setns` and ends ([`in_netns`]).

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::fd::{AsFd, AsRawFd as _, BorrowedFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use nix::mount::{MntFlags, MsFlags, mount, umount2};
use nix::sched::{CloneFlags, setns, unshare};
use thiserror::Error;

use super::plan::{EudVeth, Netns, NodeBed, Radio, VethEnd};
use super::ports::{FileAction, LeftoverNamespaces, Namespaces, PortError};

/// Where named namespaces are, as `ip netns` keeps them.
pub(crate) const NETNS_DIR: &str = "/run/netns";

/// The calling thread's own network namespace.
const THREAD_NETNS: &str = "/proc/thread-self/ns/net";

/// The file of `netns` in `dir`.
fn path(dir: &Path, netns: Netns) -> PathBuf {
    dir.join(netns.to_string())
}

/// A network namespace this run made, held open: the proof that it exists, and the file descriptor
/// the kernel takes to move a radio or an interface into it, or to enter it. Only
/// [`NetnsFiles`]'s [`Namespaces::add`] makes one, and only [`Namespaces::delete`] takes it.
#[derive(Debug)]
pub(crate) struct NetnsFd {
    netns: Netns,
    fd: OwnedFd,
}

impl NetnsFd {
    /// The namespace.
    #[must_use]
    pub(crate) const fn netns(&self) -> Netns {
        self.netns
    }

    /// The descriptor's number, as a netlink attribute carries it.
    pub(super) fn number(&self) -> u32 {
        // An open descriptor is never negative.
        self.fd.as_raw_fd().cast_unsigned()
    }

    /// A namespace that is not one, for the fakes: its descriptor is `/dev/null`'s.
    #[cfg(test)]
    pub(super) fn fake(netns: Netns) -> Self {
        let file = File::open("/dev/null").expect("/dev/null");
        Self {
            netns,
            fd: file.into(),
        }
    }

    /// `what` in this namespace, if it is `what`'s own.
    ///
    /// # Errors
    /// [`Misplaced`] if `what` goes in another.
    pub(crate) fn place<T: InNetns>(&self, what: T) -> Result<Placed<'_, T>, Misplaced> {
        let own = what.netns();
        if own == self.netns {
            Ok(Placed { what, netns: self })
        } else {
            Err(Misplaced {
                own,
                given: self.netns,
            })
        }
    }
}

impl AsFd for NetnsFd {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// What goes in one of the run's network namespaces, which it names.
pub(crate) trait InNetns {
    /// The namespace it goes in.
    fn netns(&self) -> Netns;
}

impl<T: InNetns + ?Sized> InNetns for &T {
    fn netns(&self) -> Netns {
        T::netns(self)
    }
}

/// A radio goes in its node's namespace (ADR-093).
impl InNetns for Radio {
    fn netns(&self) -> Netns {
        Netns::Node(self.node())
    }
}

/// A veth end goes in the namespace it is created in.
impl InNetns for VethEnd {
    fn netns(&self) -> Netns {
        Self::netns(*self)
    }
}

/// A node's part of the testbed goes in the node's namespace, where its container runs.
impl InNetns for NodeBed {
    fn netns(&self) -> Netns {
        Self::netns(self)
    }
}

/// `what` with the namespace it goes in, held open: a port given one acts on `what` in its own
/// namespace and no other. Only [`NetnsFd::place`] and [`place_among`] pair them, once they found
/// that the two agree, and a placed node gives its EUD port ([`Placed::eud_port`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Placed<'a, T> {
    what: T,
    netns: &'a NetnsFd,
}

impl<'a, T> Placed<'a, T> {
    /// What goes in the namespace.
    #[must_use]
    pub(crate) const fn get(&self) -> &T {
        &self.what
    }

    /// Its namespace.
    #[must_use]
    pub(crate) const fn netns(&self) -> &'a NetnsFd {
        self.netns
    }

    /// What goes in the namespace, and the namespace.
    #[must_use]
    pub(crate) fn into_parts(self) -> (T, &'a NetnsFd) {
        (self.what, self.netns)
    }
}

impl<'a> Placed<'a, &'a NodeBed> {
    /// The node's end of its EUD link, as made, if it has an EUD: in the node's namespace, as
    /// every node's end of its own link is (`NodeBed::eud_link`, `EudVeth::node_end`).
    #[must_use]
    pub(crate) fn eud_port(&self) -> Option<Placed<'a, VethEnd>> {
        self.what.eud_link().map(|link| Placed {
            what: link.node_end(),
            netns: self.netns,
        })
    }
}

/// `what` in its own namespace among `namespaces`, if the run holds it.
pub(crate) fn place_among<T: InNetns>(namespaces: &[NetnsFd], what: T) -> Option<Placed<'_, T>> {
    let own = what.netns();
    let netns = namespaces.iter().find(|held| held.netns == own)?;
    Some(Placed { what, netns })
}

/// A node's EUD link with the namespaces of its ends, each its own: only [`PlacedVeth::new`] makes
/// one, from the link.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlacedVeth<'a> {
    /// The node's end, then the EUD's.
    ends: [Placed<'a, VethEnd>; 2],
}

impl<'a> PlacedVeth<'a> {
    /// `link`, its node's end in `node` and its EUD's in `eud`.
    ///
    /// # Errors
    /// [`Misplaced`] for the first end whose namespace is not its own.
    pub(crate) fn new(
        link: EudVeth,
        node: &'a NetnsFd,
        eud: &'a NetnsFd,
    ) -> Result<Self, Misplaced> {
        let ends = [node.place(link.node_end())?, eud.place(link.eud_end())?];
        Ok(Self { ends })
    }

    /// The node whose link it is.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn node(&self) -> skein_common::identity::NodeId {
        match self.ends[0].what.netns() {
            Netns::Node(node) | Netns::Eud(node) => node,
        }
    }

    /// Its ends: the node's, then the EUD's.
    #[must_use]
    pub(crate) const fn ends(&self) -> [Placed<'a, VethEnd>; 2] {
        self.ends
    }
}

/// What goes in one network namespace was given another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("what goes in network namespace {own} was given {given}")]
pub struct Misplaced {
    /// Its own namespace.
    pub own: Netns,
    /// The namespace it was given.
    pub given: Netns,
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
        tokio::task::spawn_blocking(move || delete(&file))
            .await
            .map_err(PortError::Task)?
    }
}

/// Runs `work` on a thread made for it, which ends with it: `unshare` and `setns` change the calling
/// thread's namespace, and on a thread of the runtime's pools they would leave later work in it
/// (ADR-093). It runs in the current span, so what it logs names the step it is part of. A panic in
/// `work` is the task's, as with [`tokio::task::spawn_blocking`].
async fn on_own_thread<T: Send + 'static>(
    name: String,
    work: impl FnOnce() -> Result<T, PortError> + Send + 'static,
) -> Result<T, PortError> {
    let span = tracing::Span::current();
    tokio::task::spawn_blocking(move || {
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
    .map_err(PortError::Task)?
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
    async fn add(&mut self, netns: Netns) -> Result<NetnsFd, PortError> {
        let dir = self.dir.clone();
        let file = path(&self.dir, netns);
        let fd = on_own_thread(format!("netns {netns}"), move || add(&dir, &file)).await?;
        Ok(NetnsFd { netns, fd })
    }

    async fn delete(&mut self, netns: NetnsFd) -> Result<(), PortError> {
        let NetnsFd { netns, fd } = netns;
        drop(fd);
        self.remove(netns).await
    }
}

impl LeftoverNamespaces for NetnsFiles {
    async fn list(&mut self) -> Result<Vec<Netns>, PortError> {
        let listing = |e| PortError::file(FileAction::List, &self.dir, e);
        let mut entries = match tokio::fs::read_dir(&self.dir).await {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(listing(e)),
        };
        let mut found = Vec::new();
        while let Some(entry) = entries.next_entry().await.map_err(listing)? {
            if let Some(netns) = entry.file_name().to_str().and_then(Netns::parse) {
                found.push(netns);
            }
        }
        found.sort_unstable();
        Ok(found)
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
            let error: &(dyn std::error::Error + 'static) = &undo;
            tracing::warn!(error, "cannot remove a namespace that cannot be opened");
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

    use skein_common::testing::node_id;
    use skein_sim_model::scenario::EudLink;

    use super::*;
    use crate::testbed::plan::{LinkState, NODE_EUD_PORT, Plan};

    /// Node 1 with an attached EUD, node 4 without one.
    fn plan() -> Plan {
        Plan::of_nodes([(node_id(1), Some(EudLink::Attached)), (node_id(4), None)])
    }

    #[test]
    fn what_goes_in_a_namespace_is_placed_only_in_its_own() {
        let plan = plan();
        let [one, four] = [&plan.nodes()[0], &plan.nodes()[1]];
        let link = one.eud_link().expect("node 1 has an EUD");
        let (own, eud) = (Netns::Node(node_id(1)), Netns::Eud(node_id(1)));
        let (own_fd, eud_fd) = (NetnsFd::fake(own), NetnsFd::fake(eud));
        let misplaced = |own, given| Err(Misplaced { own, given });
        for (case, placed, expected) in [
            (
                "node 1's EUD port in its namespace",
                own_fd.place(link.node_end()).map(drop),
                Ok(()),
            ),
            (
                "the EUD's end in the EUD's namespace",
                eud_fd.place(link.eud_end()).map(drop),
                Ok(()),
            ),
            (
                "the EUD's end in node 1's namespace",
                own_fd.place(link.eud_end()).map(drop),
                misplaced(eud, own),
            ),
            (
                "node 1's EUD port in the EUD's namespace",
                eud_fd.place(link.node_end()).map(drop),
                misplaced(own, eud),
            ),
            (
                "node 1's mesh5 radio in its namespace",
                own_fd.place(one.radios()[1]).map(drop),
                Ok(()),
            ),
            (
                "node 1's mesh24 radio in its EUD's namespace",
                eud_fd.place(one.radios()[0]).map(drop),
                misplaced(own, eud),
            ),
            (
                "node 4's radio in node 1's namespace",
                own_fd.place(four.radios()[0]).map(drop),
                misplaced(Netns::Node(node_id(4)), own),
            ),
            (
                "node 1 in its namespace",
                own_fd.place(one).map(drop),
                Ok(()),
            ),
            (
                "node 4 in node 1's namespace",
                own_fd.place(four).map(drop),
                misplaced(Netns::Node(node_id(4)), own),
            ),
        ] {
            assert_eq!(placed, expected, "{case}");
        }
    }

    #[test]
    fn an_eud_link_is_placed_only_with_each_end_in_its_own_namespace() {
        let link = EudVeth::new(node_id(1), EudLink::Attached);
        let (own, eud) = (Netns::Node(node_id(1)), Netns::Eud(node_id(1)));
        let (own_fd, eud_fd) = (NetnsFd::fake(own), NetnsFd::fake(eud));
        let placed = PlacedVeth::new(link, &own_fd, &eud_fd).expect("each end in its own");
        let ends = placed
            .ends()
            .map(|end| (end.get().netns(), end.netns().netns()));
        assert_eq!(ends, [(own, own), (eud, eud)]);
        assert_eq!(placed.node(), node_id(1));
        let other_fd = NetnsFd::fake(Netns::Eud(node_id(4)));
        for (case, node_fd, eud_fd, expected) in [
            ("swapped", &eud_fd, &own_fd, (own, eud)),
            (
                "another node's EUD",
                &own_fd,
                &other_fd,
                (eud, Netns::Eud(node_id(4))),
            ),
        ] {
            let (own, given) = expected;
            assert_eq!(
                PlacedVeth::new(link, node_fd, eud_fd).map(drop),
                Err(Misplaced { own, given }),
                "{case}"
            );
        }
    }

    #[test]
    fn what_goes_in_a_namespace_is_found_in_its_own_among_those_held_or_nowhere() {
        let held: Vec<NetnsFd> = [
            Netns::Node(node_id(1)),
            Netns::Eud(node_id(1)),
            Netns::Node(node_id(4)),
        ]
        .into_iter()
        .map(NetnsFd::fake)
        .collect();
        let found = |end: VethEnd| place_among(&held, end).map(|end| end.netns().netns());
        for (case, end, expected) in [
            (
                "node 1's EUD's end",
                EudVeth::new(node_id(1), EudLink::Detached).eud_end(),
                Some(Netns::Eud(node_id(1))),
            ),
            (
                "node 4's EUD port",
                EudVeth::new(node_id(4), EudLink::Attached).node_end(),
                Some(Netns::Node(node_id(4))),
            ),
            (
                "node 4's EUD's end, in no namespace held",
                EudVeth::new(node_id(4), EudLink::Attached).eud_end(),
                None,
            ),
        ] {
            assert_eq!(found(end), expected, "{case}");
        }
    }

    #[test]
    fn a_placed_node_gives_its_eud_port_in_its_namespace_down_and_none_without_an_eud() {
        let plan = plan();
        let [one, four] = [&plan.nodes()[0], &plan.nodes()[1]];
        let own_fd = NetnsFd::fake(Netns::Node(node_id(1)));
        let port = own_fd
            .place(one)
            .expect("its own")
            .eud_port()
            .expect("node 1 has an EUD");
        assert_eq!(
            (port.get().name(), port.get().state()),
            (NODE_EUD_PORT, LinkState::Down)
        );
        assert_eq!(port.get().netns(), port.netns().netns());
        let fd4 = NetnsFd::fake(Netns::Node(node_id(4)));
        assert!(fd4.place(four).expect("its own").eud_port().is_none());
    }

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

    #[tokio::test]
    async fn a_namespace_that_cannot_be_entered_is_named_and_the_work_never_runs() {
        // Entering one that can be needs CAP_SYS_ADMIN: the VM tests do (vm-sim-testbed).
        let tmp = tempfile::tempdir().expect("a directory");
        let missing = tmp.path().join("netns");
        let fake = NetnsFd::fake(Netns::Eud(node_id(4)));
        for (what, entrance, netns) in [
            (
                "no file in the directory",
                Entrance::Named {
                    dir: &missing,
                    netns: Netns::Node(node_id(3)),
                },
                Netns::Node(node_id(3)),
            ),
            (
                "a descriptor that is no namespace's",
                Entrance::Held(&fake),
                Netns::Eud(node_id(4)),
            ),
        ] {
            let ran = Arc::new(AtomicBool::new(false));
            let worked = Arc::clone(&ran);
            let entered = in_netns(entrance, move || {
                worked.store(true, Ordering::SeqCst);
                Ok(())
            })
            .await;
            assert!(
                matches!(entered, Err(PortError::Enter { netns: n, .. }) if n == netns),
                "{what}: {entered:?}"
            );
            assert!(!ran.load(Ordering::SeqCst), "{what}");
        }
    }
}
