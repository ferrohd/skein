// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's memory (ADR-223): what the kernel charges each node's container, and what simhost has
//! left, read each second and written into the run's `metrics/`.
//!
//! At the run's t = 0 and then every second, each node's container is read, one after the other,
//! then simhost ([`Accounts`]); each row carries the run's time its read returned. A node whose
//! container does not run has no cgroup, or one without a live process: it gives no row, which is
//! not a failure. At t = 0 every container has booted (08 §2.3), so a node whose container does
//! not run then fails the start ([`Cgroups::check`]): a path that finds nothing would give files
//! without rows. A read that fails is skipped, counted by kind, and logged once a minute with the
//! last of its kind, and when the memory stops.
//!
//! [`ThreadedMemory`] runs the sampling on a thread of its own, with a runtime of its own, beside
//! the metrics' (ADR-111), so a read never waits for a netlink dump; `watch` is what runs there,
//! and what the tests run on a paused clock with fake accounts.

use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::task::JoinError;
use tokio::time::Instant;

use self::rows::{MemoryRow, Rows};
use super::clock::{since, ticks};
use super::csv::WriterGone;
use super::ports::Entrances;
use super::recorder::{ByKind, Counted, RecorderError, Threaded, ThreadedRecorder, WorkError};
use crate::output::RunDir;

mod cgroup;
mod rows;

pub use cgroup::MemoryFileError;
pub(crate) use cgroup::{Cgroups, MACHINE_SLICE, MEMINFO};

/// How often every container and simhost are read: as the metrics (08 §2.1).
const PERIOD: Duration = super::metrics::PERIOD;
/// How often failed reads are logged, by kind: once a minute, at a sample a second.
const FAILURES_LOGGED_EVERY: u32 = 60;

/// An amount of memory, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Bytes(u64);

impl Bytes {
    /// `bytes` bytes.
    pub(crate) const fn new(bytes: u64) -> Self {
        Self(bytes)
    }

    /// `kib` KiB, as `/proc/meminfo` counts (its `kB`); `None` beyond `u64::MAX` bytes.
    pub(crate) const fn checked_from_kib(kib: u64) -> Option<Self> {
        match kib.checked_mul(1024) {
            Some(bytes) => Some(Self(bytes)),
            None => None,
        }
    }

    /// The bytes.
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

/// What the kernel charges a node's container, its cgroup (cgroup v2: the kernel's
/// `Documentation/admin-guide/cgroup-v2.rst`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ContainerMemory {
    /// All it is charged (`memory.current`).
    pub(crate) current: Bytes,
    /// The most it was charged since the cgroup was made, as the container started (`memory.peak`).
    pub(crate) peak: Bytes,
    /// Its processes' anonymous memory (`memory.stat`'s `anon`).
    pub(crate) anon: Bytes,
    /// Its page cache, tmpfs and shared memory included (`file`).
    pub(crate) file: Bytes,
    /// Its tmpfs and shared memory, part of `file` (`shmem`).
    pub(crate) shmem: Bytes,
    /// The kernel's memory on its behalf: slab, stacks, page tables, per-CPU (`kernel`).
    pub(crate) kernel: Bytes,
}

/// What simhost has (`/proc/meminfo`, proc(5)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HostMemory {
    /// The RAM its kernel can use (`MemTotal`).
    pub(crate) total: Bytes,
    /// What it could give new work without swapping (`MemAvailable`).
    pub(crate) available: Bytes,
}

/// The memory of the nodes' containers and of simhost, as the kernel accounts it (ADR-223): the
/// port the memory's loop reads through.
pub(crate) trait Accounts {
    /// What `node`'s container is charged; `None` if it does not run: its unit has no cgroup, or
    /// one without a live process.
    fn container(
        &self,
        node: NodeId,
    ) -> impl Future<Output = Result<Option<ContainerMemory>, AccountError>> + Send;

    /// What simhost has.
    fn host(&self) -> impl Future<Output = Result<HostMemory, AccountError>> + Send;
}

/// Samples the containers of `nodes` and simhost with `accounts` from `start`, the run's t = 0, and
/// every [`PERIOD`] after, handing the rows to `rows` and having them written out after each
/// sample. Returns only if the rows cannot be written.
async fn watch<A: Accounts>(
    nodes: &[NodeId],
    accounts: &A,
    rows: &Rows,
    start: Instant,
) -> RecorderError<MemoryError> {
    let mut ticks = ticks(start, PERIOD);
    // Dropped with the work when the memory stops, which logs the failures left.
    let mut failures = Failures::new(FAILURES_LOGGED_EVERY);
    loop {
        ticks.tick().await;
        if let Err(gone) = sample(nodes, accounts, rows, start, &mut failures).await {
            return gone.into();
        }
        if let Err(gone) = rows.flush().await {
            return gone.into();
        }
        failures.tick();
    }
}

/// Reads each of `nodes`' containers, then simhost: their rows go to `rows`, their failed reads to
/// `failures`.
async fn sample<A: Accounts>(
    nodes: &[NodeId],
    accounts: &A,
    rows: &Rows,
    start: Instant,
    failures: &mut Failures,
) -> Result<(), WriterGone> {
    for &node in nodes {
        match accounts.container(node).await {
            Ok(Some(memory)) => {
                let t = since(start);
                rows.send(MemoryRow::Container { t, node, memory }).await?;
            }
            Ok(None) => {}
            Err(e) => failures.add(e),
        }
    }
    match accounts.host().await {
        Ok(memory) => {
            let t = since(start);
            rows.send(MemoryRow::Host { t, memory }).await?;
        }
        Err(e) => failures.add(e),
    }
    Ok(())
}

/// Failed reads by kind, logged every [`FAILURES_LOGGED_EVERY`] samples.
type Failures = ByKind<AccountError>;

/// The run's memory on a thread of its own, with a runtime of its own (ADR-223): the nodes'
/// containers' cgroups and simhost's memory read, the rows written into the run's directory.
#[derive(Debug)]
pub(crate) struct ThreadedMemory {
    nodes: Vec<NodeId>,
    dir: RunDir,
    accounts: Cgroups,
}

impl ThreadedMemory {
    /// The memory of `nodes`' containers and of simhost, read from `accounts`, written into `dir`.
    #[must_use]
    pub(crate) const fn new(nodes: Vec<NodeId>, dir: RunDir, accounts: Cgroups) -> Self {
        Self {
            nodes,
            dir,
            accounts,
        }
    }
}

impl ThreadedRecorder for ThreadedMemory {
    type Error = MemoryError;

    /// Checks that every node's container has its cgroup, as it has at t = 0, then makes the
    /// memory's files and starts their thread.
    fn spawn(
        &self,
        start: Instant,
        _entrances: &Entrances,
    ) -> Result<Threaded<MemoryError>, RecorderError<MemoryError>> {
        self.accounts.check(&self.nodes)?;
        let (rows, writer) = rows::start(&self.dir.metrics())?;
        let nodes = self.nodes.clone();
        let accounts = self.accounts.clone();
        let start = start.into_std();
        Ok(Threaded::spawn("memory", writer, async move {
            watch(&nodes, &accounts, &rows, Instant::from_std(start)).await
        })?)
    }
}

/// Why one read of a container's or simhost's memory failed.
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(AccountErrorKind),
    vis(pub(crate)),
    derive(Display, EnumString, IntoStaticStr, VariantArray),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of an [`AccountError`] (ADR-216): what the logs count it by."
)]
pub enum AccountError {
    /// A file could not be read.
    #[error("reading {}", path.display())]
    #[strum_discriminants(strum(to_string = "memory-read"))]
    Read {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// A file does not hold what the kernel writes there.
    #[error("{}", path.display())]
    #[strum_discriminants(strum(to_string = "memory-parse"))]
    Parse {
        /// The file.
        path: PathBuf,
        /// What it holds.
        #[source]
        source: MemoryFileError,
    },
    /// The read's task panicked, or its runtime is shutting down.
    #[error("the read's task")]
    #[strum_discriminants(strum(to_string = "memory-task"))]
    Task(#[from] JoinError),
}

impl AccountError {
    /// Its kind, whose text is its label in logs (ADR-216).
    #[must_use]
    pub(crate) fn kind(&self) -> AccountErrorKind {
        self.into()
    }
}

impl TextForm for AccountErrorKind {
    const WHAT: &'static str = "memory read failure";
}

impl Counted for AccountError {
    const LOGGED_AS: &'static str = "memory reads failed in the last minute";

    fn kind(&self) -> &'static str {
        Self::kind(self).into()
    }
}

/// Why the run's memory failed, beyond what every recorder shares ([`RecorderError`]).
#[derive(Debug, Error, EnumDiscriminants)]
#[strum_discriminants(
    name(MemoryErrorKind),
    vis(pub(crate)),
    derive(Display, EnumString, IntoStaticStr, VariantArray),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`MemoryError`] (ADR-216): its label in logs."
)]
pub enum MemoryError {
    /// At t = 0 a node's container did not run where its memory is read, though every container
    /// has booted then: no cgroup there, or one without a live process.
    #[error("node {node}'s container has no cgroup with a live process at {}", path.display())]
    #[strum_discriminants(strum(to_string = "memory-no-cgroup"))]
    NoCgroup {
        /// The node.
        node: NodeId,
        /// Where its cgroup should be.
        path: PathBuf,
    },
    /// At t = 0 a node's container's memory could not be read.
    #[error("reading node {node}'s container's memory")]
    #[strum_discriminants(strum(to_string = "memory-unreadable"))]
    Unreadable {
        /// The node.
        node: NodeId,
        /// Why.
        #[source]
        source: AccountError,
    },
}

impl TextForm for MemoryErrorKind {
    const WHAT: &'static str = "memory failure";
}

impl WorkError for MemoryError {
    fn kind(&self) -> &'static str {
        MemoryErrorKind::from(self).into()
    }
}

#[cfg(test)]
mod tests;
