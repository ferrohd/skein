// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use skein_common::radio::Band;

use crate::testbed::csv::{self, RowProblem, RunTime, node};

use super::{Detail, EventLog, EventRecord, EventRow, Note};

impl EventLog {
    /// A log that writes its rows into `device`, without a header: for the tests, on `/dev/null`
    /// or `/dev/full`, which [`EventLog::start`] refuses as files that exist.
    ///
    /// # Panics
    /// If `device` cannot be opened for writing.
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
}

/// Reads `events.csv` at `path` back into its rows, each rebuilt from its columns: for the tests,
/// which compare the rows a play wrote.
///
/// # Panics
/// If it cannot be read, or holds a row the log does not write.
#[track_caller]
pub(in crate::testbed::events) fn read_rows(path: &Path) -> Vec<EventRow> {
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
