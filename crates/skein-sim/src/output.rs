// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's directory (08 §2.6, ADR-110): what a run measured, and what it takes to read it.
//! `skein-sim run --out DIR` names it; by default it is `RUNS_DIR/<scenario>/<UTC time>/`, to
//! the millisecond, so two runs of a scenario never get one directory. It
//! holds:
//! - `scenario.toml`: the scenario as run, the text it was loaded from;
//! - each route file the scenario names, as it was read, at its path within the scenario's
//!   directory, so the scenario runs again from this one;
//! - `run.toml`: the run's scenario, seed, size and duration, skein-sim's version, what it ran on
//!   ([`provenance`](crate::provenance), ADR-135), when its t = 0 was (UTC) with how long its
//!   testbed and each container took to come up (ADR-223), and how it ended (and when, if it was
//!   stopped); the last three are added when they happen;
//! - `flows/<name>.csv`: each flow's rows (ADR-110);
//! - `metrics/*.csv`: every node's state each second (ADR-111), its container's memory and
//!   simhost's (ADR-223);
//! - `events.csv`: the events as played (ADR-111);
//! - `report/`: the run's report (ADR-127, ADR-135), once it ended: `asserts.csv`, each assert's
//!   verdicts, and `report.md` with each assert's plot in `plots/`.
//!
//! A directory that exists and is not empty is refused, so a run never writes over another's; so
//! is a scenario with a route file at one of the directory's own names, or under one. Files are
//! made new, never written over; `run.toml` is replaced whole each time (written aside, then
//! renamed), so a reader never sees half of it.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use skein_common::identity::NodeId;
use skein_sim_model::comparison::CompareName;
use skein_sim_model::scenario::{
    AssertName, NodeCount, NodeCountError, RouteFile, Run, Scenario, ScenarioName,
};
use thiserror::Error;

use crate::fs::{
    Durability, FileMode, Refused, ReplaceError, create_new_with, refuse_non_empty, replace,
};
use crate::provenance::{Fact, FactName, Provenance};

pub use columns::NotAStruct;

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
/// The run's record while it is written, before it replaces [`RUN_TOML`].
const RUN_TOML_ASIDE: &str = "run.toml.new";
/// The scenario as run.
const SCENARIO_TOML: &str = "scenario.toml";
/// The run's report.
const REPORT: &str = "report";
/// The names the directory keeps for its own files: no route file may be at one, or under one.
const OWN_NAMES: [&str; 7] = [
    SCENARIO_TOML,
    RUN_TOML,
    RUN_TOML_ASIDE,
    FLOWS,
    METRICS,
    EVENTS,
    REPORT,
];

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
    /// What it ran on (ADR-135), recorded before the testbed is built.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provenance: Option<ProvenanceRecord>,
    /// The run's t = 0 (ADR-105), RFC 3339 in UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<Timestamp>,
    /// How long its testbed and each container took to come up (ADR-223), recorded with its t = 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    setup: Option<SetupRecord>,
    /// How it ended: `elapsed`, `stopped` or its failure's kind ([`RunDir::record_end`]). Text,
    /// as it is read back: a failure's kind is any error's label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ending: Option<String>,
    /// When it was stopped, from its t = 0, if it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stopped_s: Option<f64>,
}

/// What `run.toml` holds of a run's provenance: each fact that was read, by its name, and why each
/// other could not be.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ProvenanceRecord {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    known: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    unknown: BTreeMap<String, String>,
}

impl ProvenanceRecord {
    fn of(provenance: &Provenance) -> Self {
        let mut record = Self::default();
        for (name, fact) in provenance.facts() {
            let name = <&str>::from(name).to_owned();
            match fact {
                Fact::Known(text) => record.known.insert(name, text.clone()),
                Fact::Unknown(why) => record.unknown.insert(name, why.clone()),
            };
        }
        record
    }

    /// The provenance it records; `None` unless it holds each fact once, and nothing else.
    fn provenance(mut self) -> Option<Provenance> {
        let provenance = Provenance::from_facts(|name: FactName| {
            let name: &str = name.into();
            match (self.known.remove(name), self.unknown.remove(name)) {
                (Some(text), None) => Some(Fact::Known(text)),
                (None, Some(why)) => Some(Fact::Unknown(why)),
                (Some(_), Some(_)) | (None, None) => None,
            }
            .ok_or(())
        })
        .ok()?;
        (self.known.is_empty() && self.unknown.is_empty()).then_some(provenance)
    }
}

/// How long a run's testbed took to come up, and each node's container (ADR-223), which `run.toml`
/// records with its t = 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Setup {
    /// From the setup's start, the medium's, until the testbed was up.
    pub(crate) took: Duration,
    /// Each node's container, from the start of the boots, which start together (ADR-098), until
    /// its start job ended: what the template's start timeout bounds.
    pub(crate) boots: BTreeMap<NodeId, Duration>,
}

/// What `run.toml` holds of a run's [`Setup`], in whole milliseconds, those below each time, as
/// `events.csv`'s `took_ms` (ADR-111): a table, and each node's boot in a table of its own, by node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetupRecord {
    took_ms: u64,
    boot_ms: BTreeMap<NodeKey, u64>,
}

impl SetupRecord {
    fn of(setup: &Setup) -> Self {
        Self {
            took_ms: millis(setup.took),
            boot_ms: setup
                .boots
                .iter()
                .map(|(&node, &boot)| (NodeKey(node), millis(boot)))
                .collect(),
        }
    }
}

/// `duration` in whole milliseconds, those below it; `u64::MAX` beyond.
fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// A node as a key of `run.toml`: its ID's text, as a TOML key is, in the nodes' order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct NodeKey(NodeId);

impl Serialize for NodeKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for NodeKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse::<i64>()
            .map_err(serde::de::Error::custom)
            .and_then(|n| NodeId::try_from(n).map_err(serde::de::Error::custom))
            .map(Self)
    }
}

/// The text of [`RunEnding::Elapsed`] in `run.toml`.
const ELAPSED: &str = "elapsed";
/// The text of [`RunEnding::Stopped`] in `run.toml`, with its time in `stopped_s`.
const STOPPED: &str = "stopped";

/// How a run that held its testbed to the end ended, which bounds its samples (ADR-127 item 6).
/// `run.toml` records it, or the kind of the failure that ended the run instead; its display is
/// what the report says of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunEnding {
    /// The scenario's duration elapsed.
    Elapsed,
    /// It was told to stop first.
    Stopped {
        /// When, from its t = 0.
        after: Duration,
    },
}

impl RunEnding {
    /// When the measurements of a run of `duration` end, from its t = 0: at its end, or at its
    /// stop.
    #[must_use]
    pub const fn end(self, duration: Duration) -> Duration {
        match self {
            Self::Elapsed => duration,
            Self::Stopped { after } => after,
        }
    }
}

impl fmt::Display for RunEnding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Elapsed => f.write_str("the scenario's duration elapsed"),
            Self::Stopped { after } => write!(
                f,
                "stopped at {} s: no samples after it",
                after.as_secs_f64()
            ),
        }
    }
}

/// A run as its `run.toml` records it, read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// Its size.
    pub nodes: NodeCount,
    /// The version of skein-sim that ran it.
    pub skein_sim: String,
    /// What it ran on; `None` if it was not recorded: it was made before it was read.
    pub provenance: Option<Provenance>,
    /// Its t = 0; `None` if it never started.
    pub start: Option<Timestamp>,
    /// How it ended, or the kind of the failure that ended it; `None` if it has not: it runs, or
    /// was killed.
    pub ending: Option<Result<RunEnding, String>>,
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

    /// Makes the directory of `run`, a run of `scenario`, at `path`, with its parents, and writes
    /// `scenario.toml` (the text `scenario` was loaded from), its route files as they were read,
    /// `run.toml`, and an empty `flows/` and `metrics/`.
    ///
    /// # Errors
    /// [`OutputError::RouteAtOwnName`] if a route file is at one of the directory's own names, and
    /// nothing is made; [`OutputError::NotEmpty`] if `path` exists and holds anything;
    /// [`OutputError::Io`] if a file cannot be written.
    pub fn create(path: PathBuf, scenario: &Scenario, run: &Run) -> Result<Self, OutputError> {
        if let Some((file, own)) = scenario
            .routes()
            .find_map(|(file, _)| own_name(file).map(|own| (file, own)))
        {
            return Err(OutputError::RouteAtOwnName {
                file: file.clone(),
                own,
            });
        }
        refuse_non_empty(&path).map_err(|refused| OutputError::refused(&path, refused))?;
        let dir = Self { path };
        for sub in [dir.flows(), dir.metrics()] {
            fs::create_dir_all(&sub).map_err(|e| OutputError::io("create", &sub, e))?;
        }
        dir.create_file(Path::new(SCENARIO_TOML), scenario.source())?;
        for (file, text) in scenario.routes() {
            dir.create_file(file.as_path(), text)?;
        }
        dir.write(&RunRecord {
            scenario: run.name().clone(),
            seed: run.seed().get(),
            nodes: u8::try_from(run.nodes().len()).unwrap_or(u8::MAX),
            duration_s: run.duration().as_secs_f64(),
            skein_sim: env!("CARGO_PKG_VERSION").to_owned(),
            provenance: None,
            start: None,
            setup: None,
            ending: None,
            stopped_s: None,
        })?;
        Ok(dir)
    }

    /// The directory of an earlier run at `path`, which holds its `run.toml`.
    ///
    /// # Errors
    /// [`OutputError`] if `run.toml` cannot be read, or is not a run's record.
    pub fn open(path: PathBuf) -> Result<Self, OutputError> {
        let dir = Self { path };
        dir.read()?;
        Ok(dir)
    }

    /// The run as its `run.toml` records it.
    ///
    /// # Errors
    /// [`OutputError`] if `run.toml` cannot be read, or is not a run's record: a size that is no
    /// node count, one stopped without its time, or with a time that is not one, or a provenance
    /// without each fact once.
    pub fn recorded(&self) -> Result<Recorded, OutputError> {
        let record = self.read()?;
        let nodes =
            NodeCount::try_from(i64::from(record.nodes)).map_err(|source| OutputError::Nodes {
                path: self.path.join(RUN_TOML),
                source,
            })?;
        let provenance = record
            .provenance
            .map(|provenance| {
                provenance
                    .provenance()
                    .ok_or_else(|| OutputError::Provenance(self.path.join(RUN_TOML)))
            })
            .transpose()?;
        let invalid = || OutputError::Ending(self.path.join(RUN_TOML));
        let ending = match (record.ending, record.stopped_s) {
            (None, None) => None,
            (Some(ending), None) if ending == ELAPSED => Some(Ok(RunEnding::Elapsed)),
            (Some(ending), Some(after)) if ending == STOPPED => Some(Ok(RunEnding::Stopped {
                after: Duration::try_from_secs_f64(after).map_err(|_negative| invalid())?,
            })),
            (Some(ending), None) if ending != STOPPED => Some(Err(ending)),
            (Some(_) | None, _) => return Err(invalid()),
        };
        Ok(Recorded {
            nodes,
            skein_sim: record.skein_sim,
            provenance,
            start: record.start,
            ending,
        })
    }

    /// The scenario as run.
    #[must_use]
    pub fn scenario(&self) -> PathBuf {
        self.path.join(SCENARIO_TOML)
    }

    /// Where the run's report goes.
    #[must_use]
    pub fn report(&self) -> PathBuf {
        self.path.join(REPORT)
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

    /// Records what the run runs on, `provenance`, in `run.toml`.
    ///
    /// # Errors
    /// [`OutputError`] if `run.toml` cannot be read or written.
    pub fn record_provenance(&self, provenance: &Provenance) -> Result<(), OutputError> {
        let mut record = self.read()?;
        record.provenance = Some(ProvenanceRecord::of(provenance));
        self.write(&record)
    }

    /// Records the run's t = 0, `start`, in `run.toml`, with how long its testbed and each
    /// container took to come up, `setup`.
    ///
    /// # Errors
    /// [`OutputError`] if `run.toml` cannot be read or written.
    pub(crate) fn record_start(&self, start: Timestamp, setup: &Setup) -> Result<(), OutputError> {
        let mut record = self.read()?;
        record.start = Some(start);
        record.setup = Some(SetupRecord::of(setup));
        self.write(&record)
    }

    /// Records how the run ended in `run.toml`: `ending`, or the kind of the failure that ended it
    /// (its stable, low-cardinality label).
    ///
    /// # Errors
    /// [`OutputError`] if `run.toml` cannot be read or written.
    pub fn record_end(&self, ending: Result<RunEnding, &str>) -> Result<(), OutputError> {
        let mut record = self.read()?;
        let (text, stopped_s) = match ending {
            Ok(RunEnding::Elapsed) => (ELAPSED, None),
            Ok(RunEnding::Stopped { after }) => (STOPPED, Some(after.as_secs_f64())),
            Err(kind) => (kind, None),
        };
        record.ending = Some(text.to_owned());
        record.stopped_s = stopped_s;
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
        let aside = self.path.join(RUN_TOML_ASIDE);
        replace(
            &path,
            &aside,
            text.as_bytes(),
            Durability::Unsynced,
            FileMode::STD,
        )
        .map_err(|e| match e {
            ReplaceError::Stage(e) => OutputError::io("write", &aside, e),
            ReplaceError::Rename(e) => OutputError::io("replace", &path, e),
        })
    }

    /// Writes `text` into a new file at `relative`, a path within the directory, with its
    /// parents: never over a file that is there.
    fn create_file(&self, relative: &Path, text: &str) -> Result<(), OutputError> {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| OutputError::io("create", parent, e))?;
        }
        create_new_with(&path, text.as_bytes(), FileMode::STD)
            .map_err(|e| OutputError::io("write", &path, e))
    }
}

impl Recorded {
    /// How the run ended, if it ended as a run its measurements can judge: its duration elapsed,
    /// or it was stopped.
    ///
    /// # Errors
    /// [`Unjudgeable`] if the run failed, or has not ended: it still runs, or it was killed.
    pub fn judgeable(&self) -> Result<RunEnding, Unjudgeable> {
        match &self.ending {
            Some(Ok(ending)) => Ok(*ending),
            Some(Err(kind)) => Err(Unjudgeable::Failed(kind.clone())),
            None => Err(Unjudgeable::NotEnded),
        }
    }
}

/// Why a run's measurements judge nothing.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Unjudgeable {
    /// It failed, with the failure's kind.
    #[error("the run failed ({0}): its measurements judge nothing")]
    Failed(String),
    /// It has not ended.
    #[error("the run has not ended: it still runs, or it was killed")]
    NotEnded,
}

/// The directory's own name that `file` is at, or under.
fn own_name(file: &RouteFile) -> Option<&'static str> {
    OWN_NAMES
        .into_iter()
        .find(|own| file.as_path().starts_with(own))
}

/// Why a run's directory cannot be made or written.
#[derive(Debug, Error)]
pub enum OutputError {
    /// The directory holds another run's files, or others.
    #[error("{} exists and is not empty: a run never writes over another's", .0.display())]
    NotEmpty(PathBuf),
    /// A route file of the scenario is at a name the directory keeps for its own files, or under
    /// it: one would be written over the other.
    #[error(
        "route file {} is at {own}, which the run's directory keeps for its own",
        file.as_path().display()
    )]
    RouteAtOwnName {
        /// The route file, within the scenario's directory.
        file: RouteFile,
        /// The directory's own name.
        own: &'static str,
    },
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
    /// `run.toml`'s size is no node count.
    #[error("{} records a size no run has", path.display())]
    Nodes {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: NodeCountError,
    },
    /// `run.toml`'s ending is not one a run records: stopped without its time, or a time without
    /// a stop.
    #[error("{} records an ending no run has", .0.display())]
    Ending(PathBuf),
    /// `run.toml`'s provenance does not hold each fact once, known or unknown, and nothing else.
    #[error("{} records a provenance without each of its facts once", .0.display())]
    Provenance(PathBuf),
    /// An assert's plot cannot be drawn.
    #[error("cannot draw the plot of assert {assert}")]
    Plot {
        /// The assert.
        assert: AssertName,
        /// Why.
        #[source]
        source: report::DrawError,
    },
    /// A comparison's plot cannot be drawn.
    #[error("cannot draw the plot of comparison {compare}")]
    ComparePlot {
        /// The comparison.
        compare: CompareName,
        /// Why.
        #[source]
        source: report::DrawError,
    },
    /// A file's rows' record names no columns: a bug.
    #[error(transparent)]
    Columns(#[from] NotAStruct),
}

impl OutputError {
    fn io(action: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            action,
            path: path.to_owned(),
            source,
        }
    }

    /// The error of `dir`, a directory that must hold nothing, refused.
    fn refused(dir: &Path, refused: Refused) -> Self {
        match refused {
            Refused::NotEmpty => Self::NotEmpty(dir.to_owned()),
            Refused::Unreadable(source) => Self::io("read", dir, source),
        }
    }
}

pub(crate) mod columns;
pub mod comparison;
pub mod report;

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
