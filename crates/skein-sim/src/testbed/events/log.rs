// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The events as played (08 §2.6, ADR-111): `events.csv` in the run's directory, a row for each
//! event once done and one for each jammer's end, which its journal line says too; its columns
//! are [`EventRecord`]'s fields.
//!
//! - `t_s` is the event's time in the scenario; `late_ms` how late it started.
//! - `node`, `peer` and `band` are what it acts on: a link's two nodes, the band of a jammer, a
//!   radar or a single-band link event.
//! - `took_ms`, `off_s` and `on_s` are a power event's (ADR-108): how long it took, and when its
//!   node went off and came on the air, from the run's t = 0.
//! - `links` is how many link directions an event of the medium set: those its own set sent, none
//!   if a set before it, at its time or later, sent them already (ADR-124).
//! - `note` is `end` on a jammer's end, `placeholder` on an event that does nothing yet (the
//!   uplink events until S6.01).
//!
//! Events are few, so each row is written out before the play goes on: one write, no fsync. A row
//! that cannot be written ends the run at its event (ADR-111 item 8). [`read`] reads the file back
//! into the events as played, for the run's asserts (ADR-127).

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use skein_common::regulatory::Band;
use skein_sim_model::ids::Link;
use skein_sim_model::records::{Acted, PlayedEvent};
use skein_sim_model::scenario::{Action, EventKind, OnBands};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use crate::testbed::csv::{self, CsvError, FileSpec, ReadError, RowProblem, RunTime, millis, node};

/// What a row is besides an event done. The text form is the `note` column's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
enum Note {
    /// A jammer's end.
    #[strum(to_string = "end")]
    End,
    /// An event that does nothing yet.
    #[strum(to_string = "placeholder")]
    Placeholder,
}

impl TextForm for Note {
    const WHAT: &'static str = "event note";
}

/// A row of `events.csv`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::testbed) struct EventRow {
    /// The event's time in the scenario.
    pub(super) at: Duration,
    /// Its kind.
    pub(super) kind: EventKind,
    /// What it acts on.
    pub(super) node: Option<NodeId>,
    pub(super) peer: Option<NodeId>,
    pub(super) band: Option<Band>,
    /// How late it started.
    pub(super) late: Duration,
    /// What else the row says, which depends on the event.
    pub(super) detail: Detail,
}

/// What a row of `events.csv` says besides its event, its targets and how late it started: the
/// columns each kind of row fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::testbed) enum Detail {
    /// Nothing more: an EUD event or a radar.
    Plain,
    /// An event of the medium, a link event or a jammer's start: how many link directions it set
    /// (`links`).
    Medium {
        /// The link directions it set.
        links: usize,
    },
    /// A jammer's end: how many link directions it set (`links`), and the note `end`.
    JamEnd {
        /// The link directions it set.
        links: usize,
    },
    /// An event that does nothing yet: the note `placeholder`.
    Placeholder,
    /// A power event (ADR-108): how long it took (`took_ms`), and when its node went off and came
    /// on the air, from the run's t = 0 (`off_s`, `on_s`), if it did.
    Power {
        /// How long it took.
        took: Duration,
        /// When its node went off the air.
        off: Option<Duration>,
        /// When its node came on the air.
        on: Option<Duration>,
    },
}

impl EventRow {
    /// A row of `action` at `at`, late by `late`, with its targets and `detail`.
    pub(super) const fn of(action: Action, at: Duration, late: Duration, detail: Detail) -> Self {
        let (node, peer, band) = targets(action);
        Self {
            at,
            kind: action.kind(),
            node,
            peer,
            band,
            late,
            detail,
        }
    }

    /// The row of the end of `node`'s jammer on `band` at `at`, late by `late`, which set `links`
    /// link directions.
    pub(super) const fn jam_end(
        at: Duration,
        node: NodeId,
        band: Band,
        late: Duration,
        links: usize,
    ) -> Self {
        Self {
            at,
            kind: EventKind::JamBand,
            node: Some(node),
            peer: None,
            band: Some(band),
            late,
            detail: Detail::JamEnd { links },
        }
    }
}

/// What `action` acts on: its node, a link's other node, and its band.
const fn targets(action: Action) -> (Option<NodeId>, Option<NodeId>, Option<Band>) {
    match action {
        Action::Power { node, .. } | Action::Uplink { node, .. } | Action::Eud { node, .. } => {
            (Some(node), None, None)
        }
        Action::Radar { node } => (Some(node), None, Some(Band::Mesh5)),
        Action::Link { link, bands, .. } => {
            let [a, b] = link.nodes();
            let band = match bands {
                OnBands::Both => None,
                OnBands::One(band) => Some(band),
            };
            (Some(a), Some(b), band)
        }
        Action::Jam { node, band, .. } => (Some(node), None, Some(band)),
    }
}

/// A row as it is written (`S`: `&'static str`) and read (`String`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct EventRecord<S> {
    t_s: RunTime,
    kind: S,
    node: Option<u8>,
    peer: Option<u8>,
    band: Option<S>,
    late_ms: u64,
    took_ms: Option<u64>,
    off_s: Option<RunTime>,
    on_s: Option<RunTime>,
    links: Option<usize>,
    note: Option<S>,
}

impl EventRow {
    /// The row as it is written.
    fn record(&self) -> EventRecord<&'static str> {
        let mut record = EventRecord {
            t_s: RunTime::of(self.at),
            kind: self.kind.into(),
            node: self.node.map(NodeId::get),
            peer: self.peer.map(NodeId::get),
            band: self.band.map(Into::into),
            late_ms: millis(self.late),
            took_ms: None,
            off_s: None,
            on_s: None,
            links: None,
            note: None,
        };
        match self.detail {
            Detail::Plain => {}
            Detail::Medium { links } => record.links = Some(links),
            Detail::JamEnd { links } => {
                record.links = Some(links);
                record.note = Some(Note::End.into());
            }
            Detail::Placeholder => record.note = Some(Note::Placeholder.into()),
            Detail::Power { took, off, on } => {
                record.took_ms = Some(millis(took));
                record.off_s = off.map(RunTime::of);
                record.on_s = on.map(RunTime::of);
            }
        }
        record
    }
}

/// Reads `events.csv` at `path`: each event as played, when it started (its time in the scenario,
/// and how late it started), its kind and what it acted on: a link event's link, any other event's
/// node, and the band it acted on alone. A jammer's end is not an event of its own.
///
/// # Errors
/// [`ReadError`] if it cannot be read, or is not what the events' writer writes.
pub(crate) fn read(path: &Path) -> Result<Vec<PlayedEvent>, ReadError> {
    csv::read(path, |record: EventRecord<String>| {
        let kind: EventKind = record.kind.parse()?;
        let note = record.note.as_deref().map(str::parse::<Note>).transpose()?;
        let band = record.band.as_deref().map(str::parse::<Band>).transpose()?;
        let at_node = node(record.node.ok_or(RowProblem::Missing("node"))?)?;
        let peer = record.peer.map(node).transpose()?;
        let on = match (on_link(kind), peer) {
            (true, Some(peer)) => {
                Acted::Link(Link::new(at_node, peer).ok_or(RowProblem::NotALink(at_node))?)
            }
            (false, None) => Acted::Node(at_node),
            (true, None) => return Err(RowProblem::Missing("peer")),
            (false, Some(_)) => return Err(RowProblem::Extra("peer")),
        };
        Ok(match note {
            Some(Note::End) => None,
            Some(Note::Placeholder) | None => Some(PlayedEvent {
                at: record
                    .t_s
                    .duration()
                    .saturating_add(Duration::from_millis(record.late_ms)),
                kind,
                on,
                band,
            }),
        })
    })
}

/// Whether an event of `kind` acts on a link, whose other node is its row's `peer`.
const fn on_link(kind: EventKind) -> bool {
    match kind {
        EventKind::LinkCut | EventKind::LinkRestore | EventKind::LinkDegrade => true,
        EventKind::NodeDown
        | EventKind::NodeUp
        | EventKind::Crash
        | EventKind::Reboot
        | EventKind::Radar
        | EventKind::UplinkDown
        | EventKind::UplinkUp
        | EventKind::UplinkUnreachable
        | EventKind::EudAttach
        | EventKind::EudDetach
        | EventKind::JamBand => false,
    }
}

/// Reads `events.csv` at `path` back into its rows, each rebuilt from its columns: for the tests,
/// which compare the rows a play wrote.
///
/// # Panics
/// If it cannot be read, or holds a row the log does not write.
#[cfg(test)]
#[track_caller]
pub(super) fn read_rows(path: &Path) -> Vec<EventRow> {
    let rows = csv::read(path, |record: EventRecord<String>| {
        let note = record.note.as_deref().map(str::parse::<Note>).transpose()?;
        let power = match (record.took_ms, record.off_s, record.on_s) {
            (Some(took), off, on) => Some(Detail::Power {
                took: Duration::from_millis(took),
                off: off.map(RunTime::duration),
                on: on.map(RunTime::duration),
            }),
            (None, None, None) => None,
            (None, Some(_), _) | (None, _, Some(_)) => return Err(RowProblem::Missing("took_ms")),
        };
        let detail = match (note, record.links, power) {
            (None, None, None) => Detail::Plain,
            (None, None, Some(power)) => power,
            (None, Some(links), None) => Detail::Medium { links },
            (Some(Note::End), Some(links), None) => Detail::JamEnd { links },
            (Some(Note::Placeholder), None, None) => Detail::Placeholder,
            (Some(Note::End), None, None) => return Err(RowProblem::Missing("links")),
            (None, Some(_), Some(_)) | (Some(Note::Placeholder), Some(_), _) => {
                return Err(RowProblem::Extra("links"));
            }
            (Some(_), _, Some(_)) => return Err(RowProblem::Extra("took_ms")),
        };
        Ok(Some(EventRow {
            at: record.t_s.duration(),
            kind: record.kind.parse()?,
            node: record.node.map(node).transpose()?,
            peer: record.peer.map(node).transpose()?,
            band: record.band.as_deref().map(str::parse::<Band>).transpose()?,
            late: Duration::from_millis(record.late_ms),
            detail,
        }))
    });
    rows.unwrap_or_else(|e| panic!("{}: {e:?}", path.display()))
}

/// The run's `events.csv`, open: each row is written out before the play goes on.
#[derive(Debug)]
pub(crate) struct EventLog {
    /// The file.
    path: PathBuf,
    /// Its writer, which holds nothing between rows; none once a row could not be written.
    csv: Option<::csv::Writer<File>>,
}

impl EventLog {
    /// Makes `events.csv` at `path` with its header, written out.
    ///
    /// # Errors
    /// [`EventLogError::Rows`] if the file cannot be made.
    pub(crate) fn start(path: &Path) -> Result<Self, EventLogError> {
        let spec = FileSpec::new::<EventRecord<String>>(path.to_owned())?;
        Ok(Self {
            csv: Some(csv::create(&spec)?),
            path: path.to_owned(),
        })
    }

    /// A log that writes its rows into `device`, without a header: for the tests, on `/dev/null`
    /// or `/dev/full`, which [`EventLog::start`] refuses as files that exist.
    ///
    /// # Panics
    /// If `device` cannot be opened for writing.
    #[cfg(test)]
    #[track_caller]
    pub(in crate::testbed) fn on_device(device: &Path) -> Self {
        let file = File::options()
            .write(true)
            .open(device)
            .unwrap_or_else(|e| panic!("{}: {e}", device.display()));
        Self {
            path: device.to_owned(),
            csv: Some(
                ::csv::WriterBuilder::new()
                    .has_headers(false)
                    .from_writer(file),
            ),
        }
    }

    /// Writes `row` out before the play goes on.
    ///
    /// # Errors
    /// [`EventLogError::Rows`] if it cannot be written or written out, which ends the run; the
    /// log then writes no more rows ([`EventLogError::Stopped`]).
    pub(super) fn record(&mut self, row: EventRow) -> Result<(), EventLogError> {
        let Some(writer) = &mut self.csv else {
            return Err(EventLogError::Stopped);
        };
        // On the play loop, not on a blocking thread (deviating from `async-spawn-blocking`): one
        // write(2) of the row into the page cache, without an fsync. In the VM tests `sim-events`
        // and `sim-power`, each run once with and once without an fsync load beside it, a row was
        // at most 53 bytes and took at most 29 µs: the largest of the 12 rows of each `sim-events`
        // run and the 5 of each `sim-power` run, not a tail bound (#489, 2026-12-25). More than
        // the rule's 10 µs, but well within the up to 1 ms by which tokio's timer rounds a tick's
        // deadline up (`deadline_to_tick`), and rows come only at the events' pace. The run's own
        // log lines are written to stderr on the same thread.
        let written = write_out(writer, &self.path, row);
        if written.is_err() {
            // The run ends with this error, which `close` must not report again. The row stays in
            // the writer, whose drop tries once more to write it out and ignores a failure.
            self.csv = None;
        }
        written.map_err(EventLogError::Rows)
    }

    /// Closes the log, writing out what it still holds; one whose row could not be written has
    /// reported it already.
    ///
    /// # Errors
    /// [`EventLogError::Rows`] if it cannot be written out.
    pub(crate) fn close(self) -> Result<(), EventLogError> {
        let Some(mut writer) = self.csv else {
            return Ok(());
        };
        flush(&mut writer, &self.path).map_err(EventLogError::Rows)
    }
}

/// Writes `row` into `writer` of the file at `path` and writes it out.
fn write_out(writer: &mut ::csv::Writer<File>, path: &Path, row: EventRow) -> Result<(), CsvError> {
    writer
        .serialize(row.record())
        .map_err(|source| CsvError::Csv {
            path: path.to_owned(),
            source,
        })?;
    flush(writer, path)
}

/// Writes out what `writer` of the file at `path` holds: at most one write(2), no fsync.
fn flush(writer: &mut ::csv::Writer<File>, path: &Path) -> Result<(), CsvError> {
    writer.flush().map_err(|source| CsvError::Io {
        path: path.to_owned(),
        source,
    })
}

/// Why the events cannot be written.
#[derive(Debug, Error)]
pub enum EventLogError {
    /// The file cannot be made or written.
    #[error("writing the events")]
    Rows(#[from] CsvError),
    /// A row came after one that could not be written, which ended the run.
    #[error("the events stopped at an earlier row that could not be written")]
    Stopped,
}

impl EventLogError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Rows(e) => e.kind(),
            Self::Stopped => "event-log-stopped",
        }
    }
}

#[cfg(test)]
mod tests;
