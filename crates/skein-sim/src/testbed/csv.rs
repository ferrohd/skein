// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! CSV files of a run's measurements (ADR-110, ADR-111): the flows', the metrics' and the events'.
//! Each file is made with its header when its writer starts, and is never written over. Rows reach
//! the writer's thread over a bounded channel, so a slow disk slows the producers rather than
//! filling memory; the producers ask for the files to be written out (each second, or after each
//! row where rows are rare), so a run that fails keeps what it measured until then.

use std::fs::File;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::Duration;

use serde::{Serialize, Serializer};
use thiserror::Error;
use tokio::sync::mpsc;

/// Rows on their way to the writer: a second of a flow of 4000 datagrams a second.
const ROWS_IN_FLIGHT: usize = 4096;

/// A time from the run's t = 0, as the files write it: seconds to the microsecond.
#[derive(Debug, Clone, Copy)]
pub(super) struct RunTime(pub(super) Duration);

impl Serialize for RunTime {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!(
            "{}.{:06}",
            self.0.as_secs(),
            self.0.subsec_micros()
        ))
    }
}

/// A row a writer writes: it knows its columns.
pub(super) trait Record: Send + 'static {
    /// Writes the row into `csv`.
    fn write(&self, csv: &mut csv::Writer<File>) -> Result<(), csv::Error>;
}

/// A file of a writer: where, and its header.
#[derive(Debug, Clone)]
pub(super) struct FileSpec {
    /// The file.
    pub(super) path: PathBuf,
    /// Its columns.
    pub(super) columns: &'static [&'static str],
}

/// What producers send a writer.
#[derive(Debug)]
pub(super) enum Message<R> {
    /// A row of the file at this index.
    Row(usize, R),
    /// Write out what each file holds.
    Flush,
}

/// The producers' end of the channel to a writer.
#[derive(Debug)]
pub(super) struct Sink<R> {
    sender: mpsc::Sender<Message<R>>,
}

impl<R> Clone for Sink<R> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
        }
    }
}

/// The writer went away: it failed, and its thread says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a measurements' writer stopped")]
pub(super) struct WriterGone;

impl<R> Sink<R> {
    /// The producers' end of a channel whose other end the caller reads, as the writer would: for
    /// the tests, which read it on their paused clock.
    #[cfg(test)]
    pub(super) fn channel() -> (Self, mpsc::Receiver<Message<R>>) {
        let (sender, receiver) = mpsc::channel(ROWS_IN_FLIGHT);
        (Self { sender }, receiver)
    }

    /// Hands `row` of the file at `file` to the writer, waiting while the channel is full.
    #[expect(
        clippy::map_err_ignore,
        reason = "the error holds only the unsent row; the writer's thread says why it went"
    )]
    pub(super) async fn send(&self, file: usize, row: R) -> Result<(), WriterGone> {
        self.sender
            .send(Message::Row(file, row))
            .await
            .map_err(|_| WriterGone)
    }

    /// Asks the writer to write out what each file holds.
    #[expect(
        clippy::map_err_ignore,
        reason = "the error holds only the unsent request; the writer's thread says why it went"
    )]
    pub(super) async fn flush(&self) -> Result<(), WriterGone> {
        self.sender
            .send(Message::Flush)
            .await
            .map_err(|_| WriterGone)
    }
}

/// A writer's thread: it ends once every [`Sink`] is dropped, having written every row.
#[derive(Debug)]
pub(super) struct Writer {
    thread: JoinHandle<Result<(), CsvError>>,
}

impl Writer {
    /// Waits until the writer has written every row and ended; blocks.
    pub(super) fn join(self) -> Result<(), CsvError> {
        self.thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }
}

/// Makes each of `files` with its header (`None`: a producer without a file), and starts a writer's
/// thread named `name`; a row for the file at index i goes into `files[i]`.
pub(super) fn start<R: Record>(
    name: &str,
    files: &[Option<FileSpec>],
) -> Result<(Sink<R>, Writer), CsvError> {
    let mut open = Vec::with_capacity(files.len());
    for spec in files {
        let Some(spec) = spec else {
            open.push(None);
            continue;
        };
        let file = File::create_new(&spec.path).map_err(|source| CsvError::Io {
            path: spec.path.clone(),
            source,
        })?;
        let mut csv = csv::WriterBuilder::new()
            .has_headers(false)
            .from_writer(file);
        csv.write_record(spec.columns)
            .map_err(|source| CsvError::Csv {
                path: spec.path.clone(),
                source,
            })?;
        // A run killed before its first rows still leaves files that say what they hold.
        csv.flush().map_err(|source| CsvError::Io {
            path: spec.path.clone(),
            source,
        })?;
        open.push(Some((spec.path.clone(), csv)));
    }
    let (sender, receiver) = mpsc::channel(ROWS_IN_FLIGHT);
    let thread = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || write(receiver, open))
        .map_err(CsvError::Thread)?;
    Ok((Sink { sender }, Writer { thread }))
}

/// An open file.
type OpenFile = (PathBuf, csv::Writer<File>);

/// Writes what comes over `receiver` into `files` until every sender is gone; then writes out
/// what each holds.
fn write<R: Record>(
    mut receiver: mpsc::Receiver<Message<R>>,
    mut files: Vec<Option<OpenFile>>,
) -> Result<(), CsvError> {
    while let Some(message) = receiver.blocking_recv() {
        match message {
            Message::Row(file, row) => {
                // Rows come only for files that exist.
                let Some(Some((path, csv))) = files.get_mut(file) else {
                    continue;
                };
                row.write(csv).map_err(|source| CsvError::Csv {
                    path: path.clone(),
                    source,
                })?;
            }
            Message::Flush => flush(&mut files)?,
        }
    }
    flush(&mut files)
}

fn flush(files: &mut [Option<OpenFile>]) -> Result<(), CsvError> {
    for (path, csv) in files.iter_mut().flatten() {
        csv.flush().map_err(|source| CsvError::Io {
            path: path.clone(),
            source,
        })?;
    }
    Ok(())
}

/// Why measurements cannot be written.
#[derive(Debug, Error)]
pub enum CsvError {
    /// A file cannot be made or written out.
    #[error("{}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// A row cannot be written to a file.
    #[error("{}", path.display())]
    Csv {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: csv::Error,
    },
    /// The writer's thread cannot start.
    #[error("starting a measurements' writer")]
    Thread(#[source] std::io::Error),
}

impl CsvError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Io { .. } | Self::Csv { .. } => "rows-failed",
            Self::Thread(_) => "thread",
        }
    }
}
