// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! CSV files of a run's measurements (ADR-110, ADR-111): the flows', the metrics' and the events'.
//! Each file is made with its header when its writer starts, and is never written over; its
//! columns are the fields of its rows' record struct, in their order ([`columns`]). A recorder's
//! rows reach its writer's thread over a bounded channel ([`Rows`]), each into the file its
//! [`Record`] names, so a slow disk slows the recorder rather than filling memory; the recorders
//! ask for their files to be written out each second, so a run that fails keeps what it measured
//! until then. The events, which are few, are written on the play loop instead, each row written
//! out at once into the file [`create`] made (`EventLog`).
//!
//! A value with decimals is a [`Fixed`], a whole number of its last decimal's unit, written and
//! read back exactly: integers, as ADR-080's TX power arithmetic, not a decimal crate. A time from
//! t = 0 is a [`RunTime`]; a duration in whole units is [`millis`] or [`micros`].
//!
//! [`read`] reads a file back, for the run's asserts (ADR-127): its header must be its columns, and
//! each row is parsed into what it says once, where it is read.

use std::any::type_name;
use std::fmt;
use std::fs::File;
use std::num::NonZeroU64;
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

/// A number with `DECIMALS` decimals, exact: a whole number of its last decimal's unit, so 2176
/// with four decimals is 0.2176. Up to `u64::MAX` units.
///
/// One without decimals, or with more than a `u64` holds (19), does not build (`cargo check`,
/// which builds nothing, lets it pass):
///
/// ```compile_fail,E0080
/// use skein_sim::testbed::Fixed;
/// let none = Fixed::<0>::from(1_u64);
/// ```
///
/// ```compile_fail,E0080
/// use skein_sim::testbed::Fixed;
/// let too_many = Fixed::<20>::from(1_u64);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fixed<const DECIMALS: usize>(u64);

impl<const DECIMALS: usize> Fixed<DECIMALS> {
    /// Its units in one, 10 to the `DECIMALS`: never 0, so dividing by it cannot fail. Evaluated
    /// for each `Fixed` made, it fails the build of one without decimals or with more than 19.
    const ONE: NonZeroU64 = {
        assert!(DECIMALS > 0, "a number without decimals is an integer");
        let mut one: u64 = 1;
        let mut left = DECIMALS;
        while let Some(fewer) = left.checked_sub(1) {
            let Some(more) = one.checked_mul(10) else {
                panic!("more decimals than a u64 holds");
            };
            one = more;
            left = fewer;
        }
        match NonZeroU64::new(one) {
            Some(one) => one,
            None => panic!("a power of 10 is never 0"),
        }
    };

    /// The `f64` nearest it, the one its text parses to while it holds at most 2^53 units: an
    /// `f64` holds those exactly, and the division by its one, exact too, rounds once.
    #[expect(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "no `From` makes an f64 of a u64; exact up to 2^53, as said"
    )]
    pub(super) fn to_f64(self) -> f64 {
        self.0 as f64 / Self::ONE.get() as f64
    }
}

impl<const DECIMALS: usize> From<u64> for Fixed<DECIMALS> {
    /// `units` of its last decimal.
    fn from(units: u64) -> Self {
        // `DECIMALS` is checked for every `Fixed` made, not only for those written or read.
        let _ = Self::ONE;
        Self(units)
    }
}

impl<const DECIMALS: usize> From<u32> for Fixed<DECIMALS> {
    /// `units` of its last decimal.
    fn from(units: u32) -> Self {
        Self::from(u64::from(units))
    }
}

impl<const DECIMALS: usize> fmt::Display for Fixed<DECIMALS> {
    /// Its whole part, a point and its `DECIMALS` decimals, zero-padded: `0.0696`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}.{:0DECIMALS$}",
            self.0 / Self::ONE,
            self.0 % Self::ONE
        )
    }
}

impl<const DECIMALS: usize> FromStr for Fixed<DECIMALS> {
    type Err = FixedError;

    /// A number as it is written, and only so: digits, a point and `DECIMALS` digits, without a
    /// sign, an exponent or spaces, up to `u64::MAX` units.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || FixedError {
            text: text.to_owned(),
            decimals: DECIMALS,
        };
        let (whole, fraction) = text.split_once('.').ok_or_else(invalid)?;
        let digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        if !digits(whole) || !digits(fraction) || fraction.len() != DECIMALS {
            return Err(invalid());
        }
        let whole: u64 = whole.parse().map_err(|_beyond| invalid())?;
        let fraction: u64 = fraction.parse().map_err(|_beyond| invalid())?;
        whole
            .checked_mul(Self::ONE.get())
            .and_then(|units| units.checked_add(fraction))
            .map(Self::from)
            .ok_or_else(invalid)
    }
}

impl<const DECIMALS: usize> Serialize for Fixed<DECIMALS> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de, const DECIMALS: usize> Deserialize<'de> for Fixed<DECIMALS> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// A text that is not a [`Fixed`] of its column's decimals, as the files write one.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error(
    "not a number with {decimals} decimal{}: {text:?}",
    if *.decimals == 1 { "" } else { "s" }
)]
pub struct FixedError {
    text: String,
    decimals: usize,
}

/// A time from the run's t = 0, as the files write it: seconds to the microsecond.
pub(super) type RunTime = Fixed<6>;

impl RunTime {
    /// `time`, to the microsecond below it; beyond `u64::MAX` µs (584 942 years of 365 days) it
    /// saturates, as [`micros`] does.
    pub(super) fn of(time: Duration) -> Self {
        Self::from(micros(time))
    }

    /// The time it is.
    pub(super) const fn duration(self) -> Duration {
        Duration::from_micros(self.0)
    }
}

/// `duration` in whole milliseconds, those below it; `u64::MAX` beyond.
pub(super) fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// `duration` in whole microseconds, those below it; `u64::MAX` beyond.
pub(super) fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// A row a writer writes: it knows its file and its columns.
pub(super) trait Record: Send + 'static {
    /// The index of its file among its writer's, the `files` it [`start`]ed with.
    fn file(&self) -> usize;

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
    /// A row, of the file it names.
    Row(R),
    /// Write out what each file holds.
    Flush,
}

/// The producers' end of the channel to a writer: the rows of its files.
#[derive(Debug)]
pub(super) struct Rows<R> {
    sender: mpsc::Sender<Message<R>>,
}

impl<R> Clone for Rows<R> {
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

impl<R> Rows<R> {
    /// The producers' end of a channel whose other end the caller reads, as the writer would: for
    /// the tests, which read it on their paused clock.
    #[cfg(test)]
    pub(super) fn channel() -> (Self, mpsc::Receiver<Message<R>>) {
        let (sender, receiver) = mpsc::channel(ROWS_IN_FLIGHT);
        (Self { sender }, receiver)
    }

    /// Hands `row` to the writer, into its file, waiting while the channel is full.
    #[expect(
        clippy::map_err_ignore,
        reason = "the error holds only the unsent row; the writer's thread says why it went"
    )]
    pub(super) async fn send(&self, row: R) -> Result<(), WriterGone> {
        self.sender
            .send(Message::Row(row))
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

/// A writer's thread: it ends once every [`Rows`] is dropped, having written every row.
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
/// thread named `name`; a row whose [`Record::file`] is i goes into `files[i]`.
pub(super) fn start<R: Record>(
    name: &str,
    files: &[Option<FileSpec>],
) -> Result<(Rows<R>, Writer), CsvError> {
    let mut open = Vec::with_capacity(files.len());
    for spec in files {
        open.push(match spec {
            Some(spec) => Some((spec.path.clone(), create(spec)?)),
            None => None,
        });
    }
    let (sender, receiver) = mpsc::channel(ROWS_IN_FLIGHT);
    let thread = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || write(receiver, open))
        .map_err(CsvError::Thread)?;
    Ok((Rows { sender }, Writer { thread }))
}

/// Makes the file of `spec` with its header, written out: a run killed before its first rows
/// still leaves files that say what they hold.
///
/// # Errors
/// [`CsvError::Io`] if the file exists, or cannot be made or written out; [`CsvError::Csv`] if its
/// header cannot be written.
pub(super) fn create(spec: &FileSpec) -> Result<csv::Writer<File>, CsvError> {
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
    csv.flush().map_err(|source| CsvError::Io {
        path: spec.path.clone(),
        source,
    })?;
    Ok(csv)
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
            Message::Row(row) => {
                let file = row.file();
                // A producer without a file (`None`) sends no rows, and one that does loses them;
                // a file past the slots is a bug in the row's `Record`, which the tests catch.
                debug_assert!(
                    file < files.len(),
                    "a row of file {file}, which the writer has not: its files are 0..{}",
                    files.len()
                );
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
