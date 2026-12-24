// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's directory (08 §2.6, ADR-110): what a run measured, and what it takes to read it.
//! `skein-sim run --out DIR` names it; by default it is `RUNS_DIR/<scenario>/<UTC time>/`, to
//! the millisecond, so two runs of a scenario never get one directory. It
//! holds:
//! - `scenario.toml`: the scenario file as run;
//! - `run.toml`: the run's scenario, seed, size and duration, skein-sim's version, when its t = 0
//!   was (UTC), and how it ended; the last two are added when they happen;
//! - `flows/<name>.csv`: each flow's rows (ADR-110);
//! - `metrics/*.csv`: every node's state each second (ADR-111);
//! - `events.csv`: the events as played (ADR-111).
//!
//! A directory that exists and is not empty is refused, so a run never writes over another's.
//! `run.toml` is replaced whole each time (written aside, then renamed), so a reader never sees
//! half of it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use skein_sim_model::scenario::{Run, ScenarioName};
use thiserror::Error;

/// Where runs go by default: simhost's state directory for skein-sim.
pub(crate) const RUNS_DIR: &str = "/var/lib/skein-sim/runs";

/// The flows' CSV files, in the run's directory.
const FLOWS: &str = "flows";
/// The metrics' CSV files.
const METRICS: &str = "metrics";
/// The events as played.
const EVENTS: &str = "events.csv";
/// The run's record.
const RUN_TOML: &str = "run.toml";
/// The scenario as run.
const SCENARIO_TOML: &str = "scenario.toml";

/// A run's directory, made for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunDir {
    path: PathBuf,
}

/// What `run.toml` holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunRecord {
    scenario: ScenarioName,
    seed: u64,
    nodes: u8,
    duration_s: f64,
    skein_sim: String,
    /// The run's t = 0 (ADR-105), RFC 3339 in UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<Timestamp>,
    /// How it ended: [`RunEnding::as_str`]. Text, as it is read back: a failure's kind is any
    /// error's label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ending: Option<String>,
}

/// How a run ended, as `run.toml` records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunEnding {
    /// The scenario's duration elapsed.
    Elapsed,
    /// It was told to stop first.
    Stopped,
    /// It failed, with an error of this kind (its stable, low-cardinality label).
    Failed(&'static str),
}

impl RunEnding {
    /// Its text in `run.toml`: `elapsed`, `stopped`, or the failure's kind.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Elapsed => "elapsed",
            Self::Stopped => "stopped",
            Self::Failed(kind) => kind,
        }
    }
}

impl RunDir {
    /// The directory of a run of `scenario` that starts at `now` when `--out` names none:
    /// `RUNS_DIR/<scenario>/<YYYYMMDD>T<HHMMSS.mmm>Z`, in UTC.
    #[must_use]
    pub fn default_path(scenario: &ScenarioName, now: Timestamp) -> PathBuf {
        Path::new(RUNS_DIR)
            .join(scenario.as_str())
            .join(now.strftime("%Y%m%dT%H%M%S%.3fZ").to_string())
    }

    /// Makes the directory of `run` at `path`, with its parents, and writes `scenario.toml` (a
    /// copy of `scenario`, the file run), `run.toml` and an empty `flows/`.
    ///
    /// # Errors
    /// [`OutputError::NotEmpty`] if `path` exists and holds anything, [`OutputError::Io`] if a
    /// file cannot be written.
    pub fn create(path: PathBuf, scenario: &Path, run: &Run) -> Result<Self, OutputError> {
        match fs::read_dir(&path) {
            Ok(mut entries) => {
                if entries.next().is_some() {
                    return Err(OutputError::NotEmpty(path));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(source) => return Err(OutputError::io("read", &path, source)),
        }
        let dir = Self { path };
        for sub in [dir.flows(), dir.metrics()] {
            fs::create_dir_all(&sub).map_err(|e| OutputError::io("create", &sub, e))?;
        }
        let copy = dir.path.join(SCENARIO_TOML);
        fs::copy(scenario, &copy).map_err(|e| OutputError::io("copy the scenario to", &copy, e))?;
        dir.write(&RunRecord {
            scenario: run.name().clone(),
            seed: run.seed().get(),
            nodes: u8::try_from(run.nodes().len()).unwrap_or(u8::MAX),
            duration_s: run.duration().as_secs_f64(),
            skein_sim: env!("CARGO_PKG_VERSION").to_owned(),
            start: None,
            ending: None,
        })?;
        Ok(dir)
    }

    /// The directory.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Where the flows' CSV files go.
    #[must_use]
    pub(crate) fn flows(&self) -> PathBuf {
        self.path.join(FLOWS)
    }

    /// Where the metrics' CSV files go.
    #[must_use]
    pub(crate) fn metrics(&self) -> PathBuf {
        self.path.join(METRICS)
    }

    /// The file of the events as played.
    #[must_use]
    pub(crate) fn events(&self) -> PathBuf {
        self.path.join(EVENTS)
    }

    /// Records the run's t = 0, `start`, in `run.toml`.
    ///
    /// # Errors
    /// [`OutputError`] if `run.toml` cannot be read or written.
    pub(crate) fn record_start(&self, start: Timestamp) -> Result<(), OutputError> {
        let mut record = self.read()?;
        record.start = Some(start);
        self.write(&record)
    }

    /// Records how the run ended, `ending`, in `run.toml`.
    ///
    /// # Errors
    /// [`OutputError`] if `run.toml` cannot be read or written.
    pub fn record_end(&self, ending: RunEnding) -> Result<(), OutputError> {
        let mut record = self.read()?;
        record.ending = Some(ending.as_str().to_owned());
        self.write(&record)
    }

    fn read(&self) -> Result<RunRecord, OutputError> {
        let path = self.path.join(RUN_TOML);
        let text = fs::read_to_string(&path).map_err(|e| OutputError::io("read", &path, e))?;
        toml::from_str(&text).map_err(|source| OutputError::Record { path, source })
    }

    fn write(&self, record: &RunRecord) -> Result<(), OutputError> {
        let path = self.path.join(RUN_TOML);
        // A record of numbers and strings always serializes.
        let text = toml::to_string(record)
            .map_err(|e| OutputError::io("write", &path, io::Error::other(e)))?;
        let aside = self.path.join(format!("{RUN_TOML}.new"));
        fs::write(&aside, text).map_err(|e| OutputError::io("write", &aside, e))?;
        fs::rename(&aside, &path).map_err(|e| OutputError::io("replace", &path, e))
    }
}

/// Why a run's directory cannot be made or written.
#[derive(Debug, Error)]
pub enum OutputError {
    /// The directory holds another run's files, or others.
    #[error("{} exists and is not empty: a run never writes over another's", .0.display())]
    NotEmpty(PathBuf),
    /// A file or directory cannot be read or written.
    #[error("cannot {action} {}", path.display())]
    Io {
        /// What failed.
        action: &'static str,
        /// Where.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// `run.toml` is not a run's record.
    #[error("{} is not a run's record", path.display())]
    Record {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: toml::de::Error,
    },
}

impl OutputError {
    fn io(action: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            action,
            path: path.to_owned(),
            source,
        }
    }

    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NotEmpty(_) => "output-not-empty",
            Self::Io { .. } => "output-failed",
            Self::Record { .. } => "output-record-invalid",
        }
    }
}

#[cfg(test)]
mod tests;
