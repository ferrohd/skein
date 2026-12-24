// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The containers port with NixOS's `container@` template (ADR-090, ADR-098). Per node: the
//! template's configuration and a fresh root holding the node's `/persist/skein` files, written in
//! full or not at all; then the instance started over D-Bus (ADR-097); on removal the instance
//! stopped, then its files removed. During a run (ADR-108) a node shuts down as a stop of its
//! instance, and crashes as a kill of every process in its container: the template restarts an
//! instance that fails (`Restart=on-failure`), so the kill is followed by a stop, which cancels
//! that restart, and by a reset of its failed state, so its start rate limit never refuses the
//! next boot.
//!
//! The template (`nixos/modules/virtualisation/nixos-containers.nix`) reads `<config>/<name>.conf`
//! as the environment of `container@<name>` and runs `systemd-nspawn` on the root `<state>/<name>`.
//! It is `Type=notify`, so its start job ends once the container's systemd has booted. Its start
//! script makes the container's Nix profile and GC root directories, which removal takes too. The
//! configuration is written first and removed last, so it marks every container whose files may
//! exist.
//!
//! The container joins the node's namespace (`--network-namespace-path`) as a private-network
//! container (`--private-network`), a combination systemd's own tests run (`TEST-13-NSPAWN`). Only
//! private networking makes nspawn mount sysfs inside the namespace, leave `/proc/sys/net`
//! writable and keep `CAP_NET_ADMIN` (`nspawn.c`). Without it the node would see simhost's sysfs,
//! with none of its radios, and could not configure its interfaces.

use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{IFlags, Mode, OFlags, ResolveFlags};
use rustix::io::Errno;
use skein_common::config::{NODE_PATH, PASSPHRASE_PATH, Passphrase};
use skein_common::identity::NodeId;
use tracing::{Span, debug, warn};

use super::node_system::NodeSystem;
use super::plan::{Netns, NodeContainer};
use super::ports::{ContainerPower, Containers, FileAction, LeftoverContainers, PortError};
use super::systemd::{Unit, Units};

/// Where the template reads each container's configuration (`nixos-containers.nix`: `nixos-`
/// prefixed from `system.stateVersion` 22.05).
pub(crate) const CONTAINER_CONFIG_DIR: &str = "/etc/nixos-containers";
/// Where the template keeps each container's root (`nixos-containers.nix`).
pub(crate) const CONTAINER_STATE_DIR: &str = "/var/lib/nixos-containers";
/// Where the template's start script makes each container's Nix profiles (`nixos-containers.nix`).
pub(crate) const CONTAINER_PROFILES_DIR: &str = "/nix/var/nix/profiles/per-container";
/// Where the template's start script makes each container's GC roots (`nixos-containers.nix`).
pub(crate) const CONTAINER_GCROOTS_DIR: &str = "/nix/var/nix/gcroots/per-container";

/// The suffix of a configuration's file name.
const CONFIG_SUFFIX: &str = ".conf";
/// nspawn's flags after the template's own. The journal stays in the root: the template's
/// `--link-journal=try-guest` links it into simhost's `/var/log/journal` under a machine ID made
/// at each boot, and that link would outlive the root. `journalctl -M skein-<N>` reads it during a
/// run.
const NSPAWN_FLAGS: &str = "--link-journal=no";
/// A directory every NixOS system makes immutable (`h /var/empty - - - - +i`,
/// `activation-script.nix`). A root's cannot be removed until the flag is cleared, as
/// `nixos-container destroy` does.
const IMMUTABLE_DIR: &str = "var/empty";

/// A root and the `/persist` directories in it: `rwxr-xr-x`, so the node's services reach their
/// files.
const DIR_MODE: u32 = 0o755;
/// The template's configuration and `node.toml`: anyone may read them.
const READABLE_MODE: u32 = 0o644;
/// The passphrase: root's alone until the services that need it have users of their own (ADR-076).
const SECRET_MODE: u32 = 0o600;
/// The roots' directory, as `nixos-container create` makes it.
const STATE_DIR_MODE: u32 = 0o700;

/// Where the template keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerPaths {
    /// The configurations: `<config>/skein-<N>.conf`.
    pub(crate) config: PathBuf,
    /// The roots: `<state>/skein-<N>`.
    pub(crate) state: PathBuf,
    /// The containers' Nix profile directories: `<profiles>/skein-<N>`.
    pub(crate) profiles: PathBuf,
    /// The containers' GC root directories: `<gcroots>/skein-<N>`.
    pub(crate) gcroots: PathBuf,
}

impl ContainerPaths {
    /// simhost's: [`CONTAINER_CONFIG_DIR`], [`CONTAINER_STATE_DIR`], [`CONTAINER_PROFILES_DIR`],
    /// [`CONTAINER_GCROOTS_DIR`].
    #[must_use]
    pub(crate) fn simhost() -> Self {
        Self {
            config: PathBuf::from(CONTAINER_CONFIG_DIR),
            state: PathBuf::from(CONTAINER_STATE_DIR),
            profiles: PathBuf::from(CONTAINER_PROFILES_DIR),
            gcroots: PathBuf::from(CONTAINER_GCROOTS_DIR),
        }
    }

    fn config_file(&self, node: NodeId) -> PathBuf {
        self.config.join(format!("{}{CONFIG_SUFFIX}", name(node)))
    }

    fn root(&self, node: NodeId) -> PathBuf {
        self.state.join(name(node))
    }

    fn profile(&self, node: NodeId) -> PathBuf {
        self.profiles.join(name(node))
    }

    fn gcroot(&self, node: NodeId) -> PathBuf {
        self.gcroots.join(name(node))
    }
}

/// The containers port: an instance of simhost's `container@` template per node, controlled
/// through `U`.
#[derive(Debug)]
pub(crate) struct NodeContainers<U> {
    units: U,
    paths: ContainerPaths,
    /// Where the node namespaces are.
    netns: PathBuf,
}

impl<U: Units + Sync> NodeContainers<U> {
    /// The containers, controlled through `units`, with their files at `paths`, run in the node
    /// namespaces at `netns`.
    #[must_use]
    pub(crate) fn new(units: U, paths: ContainerPaths, netns: &Path) -> Self {
        Self {
            units,
            paths,
            netns: netns.to_owned(),
        }
    }

    /// Stops the node's container, then removes its files.
    async fn stop_and_remove(&self, node: NodeId) -> Result<(), PortError> {
        self.units.stop(Unit::Container(node)).await?;
        let paths = self.paths.clone();
        blocking(move || remove_files(&paths, node)).await
    }
}

/// A container whose files [`NodeContainers`] wrote.
#[derive(Debug)]
pub(crate) struct PreparedContainer {
    node: NodeId,
}

impl<U: Units + Sync> Containers for NodeContainers<U> {
    type Prepared = PreparedContainer;

    async fn prepare(&self, container: NodeContainer<'_>) -> Result<PreparedContainer, PortError> {
        let node = container.node();
        let files = ContainerFiles::of(container, &self.netns);
        let paths = self.paths.clone();
        blocking(move || files.write(&paths)).await?;
        Ok(PreparedContainer { node })
    }

    async fn boot(&self, container: &PreparedContainer) -> Result<(), PortError> {
        let node = container.node;
        self.units.start(Unit::Container(node)).await?;
        debug!(%node, "container booted");
        Ok(())
    }

    async fn remove(&self, container: PreparedContainer) -> Result<(), PortError> {
        self.stop_and_remove(container.node).await
    }
}

impl<U: Units + Sync> ContainerPower for NodeContainers<U> {
    async fn shut_down(&self, container: &PreparedContainer) -> Result<(), PortError> {
        let node = container.node;
        self.units.stop(Unit::Container(node)).await?;
        debug!(%node, "container shut down");
        Ok(())
    }

    async fn crash(&self, container: &PreparedContainer) -> Result<(), PortError> {
        let unit = Unit::Container(container.node);
        self.units.kill_container(container.node).await?;
        self.units.stop(unit).await?;
        self.units.reset_failed(unit).await?;
        debug!(node = %container.node, "container crashed");
        Ok(())
    }
}

impl<U: Units + Sync> LeftoverContainers for NodeContainers<U> {
    async fn list(&self) -> Result<Vec<NodeId>, PortError> {
        let paths = self.paths.clone();
        blocking(move || list(&paths)).await
    }

    async fn remove_leftover(&self, node: NodeId) -> Result<(), PortError> {
        self.stop_and_remove(node).await
    }
}

/// A node's container's name: its namespace's, `skein-<N>` (ADR-098).
fn name(node: NodeId) -> String {
    Netns::Node(node).to_string()
}

/// The node whose container `name` names, if skein-sim gives that name.
fn node_named(name: &str) -> Option<NodeId> {
    match Netns::parse(name)? {
        Netns::Node(node) => Some(node),
        Netns::Eud(_) => None,
    }
}

/// The configuration the template reads as the unit's environment: the system to boot, and the
/// namespace to boot it in, privately.
fn config_text(system: &NodeSystem, netns: &Path) -> String {
    format!(
        "SYSTEM_PATH={system}\nPRIVATE_NETWORK=1\nNETWORK_NAMESPACE_PATH={}\n\
         EXTRA_NSPAWN_FLAGS={NSPAWN_FLAGS}\n",
        netns.display()
    )
}

/// Runs file work off the runtime's thread, in the current span, so what it logs names the step it
/// is part of.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, PortError> + Send + 'static,
) -> Result<T, PortError> {
    let span = Span::current();
    tokio::task::spawn_blocking(move || span.in_scope(work))
        .await
        .map_err(PortError::Task)?
}

/// A container's files, owned by the task that writes them. The passphrase is the run's, shared,
/// not a copy (ADR-115).
struct ContainerFiles {
    node: NodeId,
    config: String,
    node_toml: String,
    passphrase: Arc<Passphrase>,
}

impl ContainerFiles {
    fn of(container: NodeContainer<'_>, netns_dir: &Path) -> Self {
        let node = container.node();
        Self {
            node,
            config: config_text(container.system(), &netns_dir.join(name(node))),
            node_toml: container.node_toml().as_str().to_owned(),
            passphrase: container.shared_passphrase(),
        }
    }

    /// Writes the configuration, then the root with `/persist/skein`; or nothing, as what a write
    /// that fails made is removed. The root must not exist, so every run's node starts from a
    /// fresh one; one that exists is not this write's, and stays.
    fn write(&self, paths: &ContainerPaths) -> Result<(), PortError> {
        create_parent(&paths.config, DIR_MODE)?;
        let config = paths.config_file(self.node);
        write_new(&config, self.config.as_bytes(), READABLE_MODE)?;
        let root = paths.root(self.node);
        if let Err(e) = create_parent(&paths.state, STATE_DIR_MODE).and_then(|()| make_dir(&root)) {
            unwrite(&config, None);
            return Err(e);
        }
        self.write_persist(&root)
            .inspect_err(|_| unwrite(&config, Some(&root)))
    }

    /// Writes `/persist/skein` in the root `root`.
    fn write_persist(&self, root: &Path) -> Result<(), PortError> {
        let node_toml = in_root(root, NODE_PATH);
        make_dirs_below(root, &node_toml)?;
        write_new(&node_toml, self.node_toml.as_bytes(), READABLE_MODE)?;
        let passphrase = in_root(root, PASSPHRASE_PATH);
        make_dirs_below(root, &passphrase)?;
        write_new(
            &passphrase,
            self.passphrase.expose_secret().as_bytes(),
            SECRET_MODE,
        )
    }
}

/// Removes what a write that failed made: the root `root`, if it made it, then the configuration
/// `config`, which stays if the root does, so the container stays a leftover that `clean` finds.
fn unwrite(config: &Path, root: Option<&Path>) {
    if let Some(root) = root
        && let Err(e) = fs::remove_dir_all(root)
    {
        warn!(root = %root.display(), error = %e, "cannot remove a container's root half written");
        return;
    }
    if let Err(e) = fs::remove_file(config) {
        warn!(config = %config.display(), error = %e, "cannot remove a container's configuration");
    }
}

/// `path`, a path inside the container, in the root `root`.
fn in_root(root: &Path, path: &str) -> PathBuf {
    root.join(path.trim_start_matches('/'))
}

/// Makes the directories between `root` and `file` that do not exist yet.
fn make_dirs_below(root: &Path, file: &Path) -> Result<(), PortError> {
    let Some(parent) = file.parent() else {
        return Ok(());
    };
    let mut missing: Vec<&Path> = parent
        .ancestors()
        .take_while(|dir| *dir != root && !dir.exists())
        .collect();
    missing.reverse();
    missing.into_iter().try_for_each(make_dir)
}

/// Makes a directory that must not exist yet, `rwxr-xr-x` whatever the umask.
fn make_dir(dir: &Path) -> Result<(), PortError> {
    DirBuilder::new()
        .mode(DIR_MODE)
        .create(dir)
        .and_then(|()| fs::set_permissions(dir, Permissions::from_mode(DIR_MODE)))
        .map_err(|e| PortError::file(FileAction::Create, dir, e))
}

/// Makes `dir` and its parents if they do not exist, with `mode`; one that exists is left as it is.
fn create_parent(dir: &Path, mode: u32) -> Result<(), PortError> {
    DirBuilder::new()
        .recursive(true)
        .mode(mode)
        .create(dir)
        .map_err(|e| PortError::file(FileAction::Create, dir, e))
}

/// Writes a file that must not exist yet, with `mode` whatever the umask.
fn write_new(path: &Path, content: &[u8], mode: u32) -> Result<(), PortError> {
    let write = || -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(path)?;
        file.set_permissions(Permissions::from_mode(mode))?;
        file.write_all(content)
    };
    write().map_err(|e| PortError::file(FileAction::Write, path, e))
}

/// Removes a stopped container's files: the root, its profile and GC root directories, then its
/// configuration. What does not exist is skipped.
fn remove_files(paths: &ContainerPaths, node: NodeId) -> Result<(), PortError> {
    let root = paths.root(node);
    clear_immutable(&root)
        .map_err(|e| PortError::file(FileAction::ClearImmutable, root.join(IMMUTABLE_DIR), e))?;
    for dir in [root, paths.profile(node), paths.gcroot(node)] {
        match fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(PortError::file(FileAction::Remove, dir, e)),
        }
    }
    let config = paths.config_file(node);
    match fs::remove_file(&config) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(PortError::file(FileAction::Remove, config, e)),
    }
}

/// Clears the immutable flag of the root's [`IMMUTABLE_DIR`], if it is a directory of its own and
/// has the flag.
fn clear_immutable(root: &Path) -> io::Result<()> {
    let Some(fd) = open_inside(root, IMMUTABLE_DIR)? else {
        return Ok(());
    };
    let flags = match rustix::fs::ioctl_getflags(&fd) {
        Ok(flags) => flags,
        // A file system without inode flags cannot have set it.
        Err(Errno::NOTTY | Errno::OPNOTSUPP) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    if flags.contains(IFlags::IMMUTABLE) {
        rustix::fs::ioctl_setflags(&fd, flags.difference(IFlags::IMMUTABLE))?;
    }
    Ok(())
}

/// The directory `path` inside the directory `root`, open: resolved as if `root` were `/`, through
/// no symbolic link (`openat2`), so a root whose `var` links elsewhere cannot make skein-sim, as
/// root, change a directory outside it. `None` if there is no such directory.
fn open_inside(root: &Path, path: &str) -> io::Result<Option<OwnedFd>> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let root = match rustix::fs::open(root, flags, Mode::empty()) {
        Ok(fd) => fd,
        Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let inside = ResolveFlags::IN_ROOT | ResolveFlags::NO_SYMLINKS;
    match rustix::fs::openat2(&root, path, flags, Mode::empty(), inside) {
        Ok(fd) => Ok(Some(fd)),
        // Nothing there, not a directory, or reached through a symbolic link.
        Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The nodes whose containers' configurations exist.
fn list(paths: &ContainerPaths) -> Result<Vec<NodeId>, PortError> {
    let failed = |e| PortError::file(FileAction::List, &paths.config, e);
    let entries = match fs::read_dir(&paths.config) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(failed(e)),
    };
    let mut nodes = Vec::new();
    for entry in entries {
        let file_name = entry.map_err(failed)?.file_name();
        let node = file_name
            .to_str()
            .and_then(|n| n.strip_suffix(CONFIG_SUFFIX))
            .and_then(node_named);
        nodes.extend(node);
    }
    nodes.sort_unstable();
    Ok(nodes)
}

#[cfg(test)]
mod tests;
