// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The memory's files (ADR-223), in the run's `metrics/`; a file's columns are its record's fields.
//! Times are seconds from the run's t = 0 to the microsecond, when the row's read returned; amounts
//! are whole bytes, as the kernel counts them.
//!
//! - `memory.csv`, [`ContainerRecord`]: each node's container whose unit runs.
//! - `simhost.csv`, [`HostRecord`]: simhost's memory.

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use skein_common::identity::NodeId;

use super::{ContainerMemory, HostMemory};
use crate::testbed::csv::{self, CsvError, FileSpec, Record, RunTime, Writer};

/// The files, in the run's `metrics/`.
const MEMORY_FILE: &str = "memory.csv";
const HOST_FILE: &str = "simhost.csv";

/// The files, in the order of their indices.
const MEMORY: usize = 0;
const HOST: usize = 1;

/// A row of one of the memory's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MemoryRow {
    /// What `node`'s container is charged.
    Container {
        /// When its read returned.
        t: Duration,
        /// The node.
        node: NodeId,
        /// What it is charged.
        memory: ContainerMemory,
    },
    /// What simhost has.
    Host {
        /// When its read returned.
        t: Duration,
        /// What it has.
        memory: HostMemory,
    },
}

/// A row of `memory.csv`, as it is written; read only for its columns.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ContainerRecord {
    t_s: RunTime,
    node: u8,
    current_bytes: u64,
    peak_bytes: u64,
    anon_bytes: u64,
    file_bytes: u64,
    shmem_bytes: u64,
    kernel_bytes: u64,
}

/// A row of `simhost.csv`, as it is written; read only for its columns.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HostRecord {
    t_s: RunTime,
    mem_total_bytes: u64,
    mem_available_bytes: u64,
}

impl Record for MemoryRow {
    fn file(&self) -> usize {
        match self {
            Self::Container { .. } => MEMORY,
            Self::Host { .. } => HOST,
        }
    }

    fn write(&self, csv: &mut ::csv::Writer<File>) -> Result<(), ::csv::Error> {
        match *self {
            Self::Container { t, node, memory } => csv.serialize(ContainerRecord {
                t_s: RunTime::of(t),
                node: node.get(),
                current_bytes: memory.current.get(),
                peak_bytes: memory.peak.get(),
                anon_bytes: memory.anon.get(),
                file_bytes: memory.file.get(),
                shmem_bytes: memory.shmem.get(),
                kernel_bytes: memory.kernel.get(),
            }),
            Self::Host { t, memory } => csv.serialize(HostRecord {
                t_s: RunTime::of(t),
                mem_total_bytes: memory.total.get(),
                mem_available_bytes: memory.available.get(),
            }),
        }
    }
}

/// The samplers' end of the channel to the memory's writer.
pub(super) type Rows = csv::Rows<MemoryRow>;

/// Makes the memory's files in `dir` with their headers, and starts their writer.
pub(super) fn start(dir: &Path) -> Result<(Rows, Writer), CsvError> {
    let files = [
        FileSpec::new::<ContainerRecord>(dir.join(MEMORY_FILE))?,
        FileSpec::new::<HostRecord>(dir.join(HOST_FILE))?,
    ];
    csv::start("memory rows", &files.map(Some))
}

#[cfg(test)]
mod tests;
