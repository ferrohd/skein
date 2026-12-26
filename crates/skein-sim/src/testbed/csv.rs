// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! CSV files of a run's measurements (ADR-110, ADR-111): the flows', the metrics' and the events'.
//! Each file is made with its header when its writer starts, and is never written over; its
//! columns are the fields of its rows' record struct, in their order ([`columns`]). Rows reach
//! the writer's thread over a bounded channel, so a slow disk slows the producers rather than
//! filling memory; the producers ask for the files to be written out (each second, or after each
//! row where rows are rare), so a run that fails keeps what it measured until then.
//!
//! [`read`] reads a file back, for the run's asserts (ADR-127): its header must be its columns, and
//! each row is parsed into what it says once, where it is read.

use std::any::type_name;
use std::fmt;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::thread::JoinHandle;
use std::time::Duration;

use serde::de::{DeserializeOwned, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use skein_common::identity::NodeId;
use skein_common::name::UnknownName;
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

/// Digits in a written time's fraction: microseconds.
const MICRO_DIGITS: usize = 6;

impl FromStr for RunTime {
    type Err = RunTimeError;

    /// A time as the files write it, and only so: seconds, a point, six digits.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || RunTimeError(text.to_owned());
        let (secs, micros) = text.split_once('.').ok_or_else(invalid)?;
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if !digits(secs) || !digits(micros) || micros.len() != MICRO_DIGITS {
            return Err(invalid());
        }
        let secs: u64 = secs.parse().map_err(|_digits| invalid())?;
        let micros: u64 = micros.parse().map_err(|_digits| invalid())?;
        Ok(Self(
            Duration::from_secs(secs).saturating_add(Duration::from_micros(micros)),
        ))
    }
}

impl<'de> Deserialize<'de> for RunTime {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// A time that is not seconds with six decimals.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("a time is seconds with six decimals: {0:?}")]
pub struct RunTimeError(String);

/// A row a writer writes: it knows its columns.
pub(super) trait Record: Send + 'static {
    /// Writes the row into `csv`.
    fn write(&self, csv: &mut csv::Writer<File>) -> Result<(), csv::Error>;
}

/// The columns of a file whose rows are `T`s: the names of `T`'s fields, in their order.
///
/// serde documents the `fields` it hands `deserialize_struct` only as a hint. `serde_derive` hands
/// it the fields a struct reads, in their declaration order, each by its name after `rename` and
/// `rename_all`, with its `alias`es beside it; and it writes the fields in that order
/// (`de/struct_.rs` and `ser.rs` of `serde_derive` 1.0.230). The columns and a row's values fall
/// out of step only for a field with an `alias`, a `skip_*` or a `rename` for one of the two ways:
/// no record has one, and each file's header test pins its columns.
///
/// # Errors
/// [`NotAStruct`] if `T` is not a struct of named fields, for which serde hands over no list of
/// them: a tuple, a map, an enum, or a struct with a `#[serde(flatten)]` field.
pub(super) fn columns<T: DeserializeOwned>() -> Result<&'static [&'static str], NotAStruct> {
    match T::deserialize(FieldNames) {
        Err(Stop::Fields(fields)) => Ok(fields),
        Ok(_) | Err(Stop::Other) => Err(NotAStruct(type_name::<T>())),
    }
}

/// A deserializer that reads nothing: it stops at a struct's list of fields, or at what is not
/// a struct.
#[derive(Debug, Clone, Copy)]
struct FieldNames;

/// Where [`FieldNames`] stopped.
#[derive(Debug, Error)]
enum Stop {
    /// At a struct's fields.
    #[error("a struct's fields")]
    Fields(&'static [&'static str]),
    /// At what is not a struct of named fields.
    #[error("not a struct of named fields")]
    Other,
}

impl serde::de::Error for Stop {
    fn custom<T: fmt::Display>(_: T) -> Self {
        Self::Other
    }
}

impl<'de> Deserializer<'de> for FieldNames {
    type Error = Stop;

    fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Stop> {
        Err(Stop::Other)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Stop> {
        Err(Stop::Fields(fields))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option
        unit unit_struct newtype_struct seq tuple tuple_struct map enum identifier ignored_any
    }
}

/// A record type that is not a struct of named fields, so it names no columns: a bug.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{0} is not a struct of named fields: it names no columns")]
pub struct NotAStruct(&'static str);

/// The header of a file of `T` rows, as it is written, without its line's end: for the tests.
///
/// # Panics
/// If `T` names no columns: at the caller's line.
#[cfg(test)]
#[track_caller]
pub(super) fn header<T: DeserializeOwned>() -> String {
    columns::<T>().expect("a record").join(",")
}

/// A file of a writer: where, and its header.
#[derive(Debug, Clone)]
pub(super) struct FileSpec {
    /// The file.
    path: PathBuf,
    /// Its columns.
    columns: &'static [&'static str],
}

impl FileSpec {
    /// The file at `path`, whose rows are `T`s: its header is their [`columns`].
    ///
    /// # Errors
    /// [`CsvError::Columns`] if `T` is not a struct of named fields.
    pub(super) fn new<T: DeserializeOwned>(path: PathBuf) -> Result<Self, CsvError> {
        Ok(Self {
            path,
            columns: columns::<T>()?,
        })
    }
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

/// Reads `path`, a file of `T` rows, each a `T` that `parse` makes into what it says, or into
/// nothing for a row that says nothing the caller needs.
///
/// # Errors
/// [`ReadError`]: `T` names no columns, the file cannot be read, its header is not `T`'s
/// [`columns`], or a row is not a `T`, or not what `parse` takes.
pub(super) fn read<T: DeserializeOwned, U>(
    path: &Path,
    mut parse: impl FnMut(T) -> Result<Option<U>, RowProblem>,
) -> Result<Vec<U>, ReadError> {
    let columns = columns::<T>()?;
    let csv_error = |source| ReadError::Csv {
        path: path.to_owned(),
        source,
    };
    let mut reader = csv::Reader::from_path(path).map_err(csv_error)?;
    let header = reader.headers().map_err(csv_error)?;
    if !header.iter().eq(columns.iter().copied()) {
        return Err(ReadError::Header {
            path: path.to_owned(),
            found: header.iter().collect::<Vec<_>>().join(","),
        });
    }
    let mut values = Vec::new();
    for (index, row) in reader.deserialize().enumerate() {
        let row: T = row.map_err(csv_error)?;
        if let Some(value) = parse(row).map_err(|source| ReadError::Row {
            path: path.to_owned(),
            row: index,
            source,
        })? {
            values.push(value);
        }
    }
    Ok(values)
}

/// The node of a file's `node` value, an ID.
pub(super) fn node(id: u8) -> Result<NodeId, RowProblem> {
    NodeId::new(id).ok_or(RowProblem::NotANode(id))
}

/// Why a row read does not say what its file's rows say.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RowProblem {
    /// A name that is not one of its column's.
    #[error(transparent)]
    Name(#[from] UnknownName),
    /// A node ID out of 1–254.
    #[error("{0} is not a node ID")]
    NotANode(u8),
    /// A link from a node to itself.
    #[error("a link from node {0} to itself")]
    NotALink(NodeId),
    /// A value its kind of row has is missing.
    #[error("its {0} is missing")]
    Missing(&'static str),
    /// A value its kind of row has not is there.
    #[error("it has a {0}, which its kind of row has not")]
    Extra(&'static str),
    /// A session's times that no session has: a step without the one before.
    #[error("a session's times out of order")]
    Progress,
}

/// Why a run's measurements cannot be read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// Its rows' record names no columns: a bug.
    #[error(transparent)]
    Columns(#[from] NotAStruct),
    /// The file cannot be read, or a row is not one of its rows.
    #[error("{}", path.display())]
    Csv {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: csv::Error,
    },
    /// Its header is not its columns: a file of another kind, or another version.
    #[error("{} is not a file of its kind: its header is {found:?}", path.display())]
    Header {
        /// The file.
        path: PathBuf,
        /// Its header.
        found: String,
    },
    /// A row does not say what its file's rows say.
    #[error("{}, row {row} after the header", path.display())]
    Row {
        /// The file.
        path: PathBuf,
        /// The row, from 0.
        row: usize,
        /// Why.
        #[source]
        source: RowProblem,
    },
}

impl ReadError {
    /// Stable, low-cardinality label.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Columns(_) => "measurements-columns",
            Self::Csv { .. } => "measurements-unreadable",
            Self::Header { .. } => "measurements-header",
            Self::Row { .. } => "measurements-row",
        }
    }
}

/// Why measurements cannot be written.
#[derive(Debug, Error)]
pub enum CsvError {
    /// A file's rows' record names no columns: a bug.
    #[error(transparent)]
    Columns(#[from] NotAStruct),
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
            Self::Columns(_) => "rows-columns",
            Self::Io { .. } | Self::Csv { .. } => "rows-failed",
            Self::Thread(_) => "thread",
        }
    }
}

#[cfg(test)]
mod tests;
