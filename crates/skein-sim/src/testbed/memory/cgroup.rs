// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The memory accounts of cgroup v2 and of procfs (ADR-223): the port the memory's loop reads
//! through, as simhost has them.
//!
//! systemd keeps its unified cgroup hierarchy at `/sys/fs/cgroup`. The container template puts each
//! instance in `machine.slice` (`Slice=machine.slice`, `nixos-containers.nix`), in a cgroup named
//! after its unit, `container@skein-<N>.service`, which holds systemd-nspawn and the container's
//! processes. systemd makes it as the unit starts, before it runs anything in it, and removes it
//! once the unit stopped. A container runs while its cgroup holds a live process (`cgroup.events`'
//! `populated 1`): one that holds none, or a file that is not there, or whose cgroup went away
//! while it was read (kernfs's `ENODEV`, `fs/kernfs/file.c`), is a container that does not run.
//! Each read runs on the runtime's blocking pool (ADR-157).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rustix::io::Errno;
use skein_common::identity::NodeId;
use thiserror::Error;

use super::{AccountError, Accounts, Bytes, ContainerMemory, HostMemory, MemoryError};
use crate::fs::blocking;
use crate::testbed::units::Unit;

/// Where systemd puts the containers' cgroups: the template's slice in its unified hierarchy.
pub(crate) const MACHINE_SLICE: &str = "/sys/fs/cgroup/machine.slice";
/// simhost's memory (proc(5)).
pub(crate) const MEMINFO: &str = "/proc/meminfo";

/// A cgroup's files the memory is read from, after whether it holds a live process.
const EVENTS: &str = "cgroup.events";
const CURRENT: &str = "memory.current";
const PEAK: &str = "memory.peak";
const STAT: &str = "memory.stat";
/// The key of `cgroup.events` that says whether the cgroup holds a live process: `1` if it or a
/// descendant does, else `0` (the kernel's `cgroup-v2.rst`).
const POPULATED: &str = "populated";
/// The keys of `memory.stat` the memory is read by, in [`Stat`]'s order.
const STAT_KEYS: [&str; 4] = ["anon", "file", "shmem", "kernel"];
/// The keys of `/proc/meminfo` the memory is read by, in [`HostMemory`]'s order.
const MEMINFO_KEYS: [&str; 2] = ["MemTotal", "MemAvailable"];
/// The unit of `/proc/meminfo`'s values: KiB (proc(5)).
const KIB_SUFFIX: &str = " kB";

/// The memory accounts of the containers' cgroups in the slice `slice`, and of simhost in
/// `meminfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cgroups {
    slice: PathBuf,
    meminfo: PathBuf,
}

impl Cgroups {
    /// The containers' cgroups in the slice `slice`, and simhost's memory in `meminfo`.
    #[must_use]
    pub(crate) fn new(slice: &Path, meminfo: &Path) -> Self {
        Self {
            slice: slice.to_owned(),
            meminfo: meminfo.to_owned(),
        }
    }

    /// `node`'s container's cgroup.
    fn cgroup(&self, node: NodeId) -> PathBuf {
        self.slice.join(Unit::Container(node).to_string())
    }

    /// Reads each of `nodes`' containers' memory, one after the other, as at t = 0, when every
    /// container has booted. Blocks, for microseconds a node.
    ///
    /// # Errors
    /// [`MemoryError::NoCgroup`] for the first node whose container has no cgroup,
    /// [`MemoryError::Unreadable`] for the first whose memory cannot be read.
    pub(super) fn check(&self, nodes: &[NodeId]) -> Result<(), MemoryError> {
        for &node in nodes {
            let path = self.cgroup(node);
            match read_container(&path) {
                Ok(Some(_)) => {}
                Ok(None) => return Err(MemoryError::NoCgroup { node, path }),
                Err(source) => return Err(MemoryError::Unreadable { node, source }),
            }
        }
        Ok(())
    }
}

impl Accounts for Cgroups {
    async fn container(&self, node: NodeId) -> Result<Option<ContainerMemory>, AccountError> {
        let path = self.cgroup(node);
        blocking(move || read_container(&path)).await
    }

    async fn host(&self) -> Result<HostMemory, AccountError> {
        let path = self.meminfo.clone();
        blocking(move || read_host(&path)).await
    }
}

/// The memory of the cgroup `dir`; `None` if it has none: it is not there, holds no live process,
/// or went away between reads.
fn read_container(dir: &Path) -> Result<Option<ContainerMemory>, AccountError> {
    match read_parsed(dir, EVENTS, parse_events)? {
        None | Some(Population::Empty) => return Ok(None),
        Some(Population::Populated) => {}
    }
    let Some(current) = read_parsed(dir, CURRENT, parse_bytes)? else {
        return Ok(None);
    };
    let Some(peak) = read_parsed(dir, PEAK, parse_bytes)? else {
        return Ok(None);
    };
    let Some(stat) = read_parsed(dir, STAT, parse_stat)? else {
        return Ok(None);
    };
    Ok(Some(ContainerMemory {
        current,
        peak,
        anon: stat.anon,
        file: stat.file,
        shmem: stat.shmem,
        kernel: stat.kernel,
    }))
}

/// The cgroup file `name` of `dir`, parsed by `parse`; `None` if it is not there, or its cgroup
/// went away as it was read.
fn read_parsed<T>(
    dir: &Path,
    name: &str,
    parse: fn(&str) -> Result<T, MemoryFileError>,
) -> Result<Option<T>, AccountError> {
    let path = dir.join(name);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if is_gone(&e) => return Ok(None),
        Err(source) => return Err(AccountError::Read { path, source }),
    };
    parse(&text)
        .map(Some)
        .map_err(|source| AccountError::Parse { path, source })
}

/// simhost's memory, in `path`.
fn read_host(path: &Path) -> Result<HostMemory, AccountError> {
    let text = fs::read_to_string(path).map_err(|source| AccountError::Read {
        path: path.to_owned(),
        source,
    })?;
    parse_meminfo(&text).map_err(|source| AccountError::Parse {
        path: path.to_owned(),
        source,
    })
}

/// Whether `e` says the file's cgroup is not there: no such file, or a cgroup removed while its
/// file was open (kernfs's `ENODEV`).
fn is_gone(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(Errno::NODEV.raw_os_error())
}

/// A cgroup file's single value, in bytes, as `memory.current` and `memory.peak` hold it: digits,
/// then a newline.
fn parse_bytes(text: &str) -> Result<Bytes, MemoryFileError> {
    let digits = text.strip_suffix('\n').unwrap_or(text);
    digits
        .parse()
        .map(Bytes::new)
        .map_err(|_not_digits| MemoryFileError::Number(digits.to_owned()))
}

/// Whether a cgroup holds a live process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Population {
    /// It holds none: its unit is starting and runs nothing in it yet, or it stopped.
    Empty,
    /// It, or a cgroup below it, holds one.
    Populated,
}

/// `cgroup.events`' text: a line per key, the key, a space, then its value; `populated`'s is `0`
/// or `1`.
fn parse_events(text: &str) -> Result<Population, MemoryFileError> {
    let value = text
        .lines()
        .filter_map(|line| line.split_once(' '))
        .find_map(|(key, value)| (key == POPULATED).then_some(value))
        .ok_or(MemoryFileError::Missing(POPULATED))?;
    match value {
        "0" => Ok(Population::Empty),
        "1" => Ok(Population::Populated),
        _ => Err(MemoryFileError::Flag(value.to_owned())),
    }
}

/// `memory.stat`'s values the memory is read by.
struct Stat {
    anon: Bytes,
    file: Bytes,
    shmem: Bytes,
    kernel: Bytes,
}

/// `memory.stat`'s text: a line per key, the key, a space, then its value in bytes. Lines of other
/// keys are not read.
fn parse_stat(text: &str) -> Result<Stat, MemoryFileError> {
    let [anon, file, shmem, kernel] =
        values(text, STAT_KEYS, |line| line.split_once(' '), parse_bytes)?;
    Ok(Stat {
        anon,
        file,
        shmem,
        kernel,
    })
}

/// `/proc/meminfo`'s text: a line per key, the key, a colon, spaces, then its value in KiB with
/// its unit.
fn parse_meminfo(text: &str) -> Result<HostMemory, MemoryFileError> {
    let [total, available] = values(
        text,
        MEMINFO_KEYS,
        |line| line.split_once(':'),
        |value| {
            let trimmed = value.trim_start();
            trimmed
                .strip_suffix(KIB_SUFFIX)
                .and_then(|digits| digits.parse().ok())
                .and_then(Bytes::checked_from_kib)
                .ok_or_else(|| MemoryFileError::Number(trimmed.to_owned()))
        },
    )?;
    Ok(HostMemory { total, available })
}

/// The values of `keys` in `text`, in their order: each line is split into its key and its value by
/// `split`, and the value of each of `keys` is parsed by `parse`; a key's first line is its value.
fn values<const N: usize>(
    text: &str,
    keys: [&'static str; N],
    split: impl Fn(&str) -> Option<(&str, &str)>,
    parse: impl Fn(&str) -> Result<Bytes, MemoryFileError>,
) -> Result<[Bytes; N], MemoryFileError> {
    let mut found: [Option<Bytes>; N] = [None; N];
    for (key, value) in text.lines().filter_map(split) {
        let Some(slot) = keys.iter().position(|&wanted| wanted == key) else {
            continue;
        };
        if found[slot].is_none() {
            found[slot] = Some(parse(value)?);
        }
    }
    let mut values = [Bytes::new(0); N];
    for ((value, found), key) in values.iter_mut().zip(found).zip(keys) {
        *value = found.ok_or(MemoryFileError::Missing(key))?;
    }
    Ok(values)
}

/// What a memory file holds that the kernel does not write there.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MemoryFileError {
    /// A value is not a whole number of bytes, or of KiB within `u64::MAX` bytes.
    #[error("{0:?} is not an amount of memory")]
    Number(String),
    /// A key the memory is read by is not there.
    #[error("no {0}")]
    Missing(&'static str),
    /// A flag is neither `0` nor `1`.
    #[error("{0:?} is not a flag")]
    Flag(String),
}

#[cfg(test)]
mod tests;
