// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the flows measured, as CSV (ADR-110): one file per flow, `<name>.csv` in the run's
//! `flows/`, made with its header when the run starts. Times are seconds from the run's t = 0, to
//! the microsecond; nodes are node IDs.
//!
//! - **Datagram flows** (`probe`, UDP `bulk`): `t_s,event,sender,receiver,seq,bytes,sent_s`, a
//!   row for each datagram `sent` and each `received`; `sent_s` is when a received datagram was
//!   sent, as its header says, and empty on a `sent` row. A datagram the sender's kernel refused
//!   (its EUD unplugged) has no row: it was never sent.
//! - **Stream flows** (TCP `bulk`): `t_s,event,sender,receiver,bytes,reason`: `connected` when a
//!   connection opens, `received` each second with the bytes of that second, `closed` with why.
//!
//! The flows hand their rows over a bounded channel to a thread that writes them, so a slow disk
//! slows the flows rather than filling memory, and files are flushed when the flows say, each
//! second, so a run that fails keeps what it measured until then.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use serde::{Serialize, Serializer};
use skein_common::config::NodeId;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::sync::mpsc;

use super::{FlowIndex, FlowPlan, Measure};

/// Rows on their way to the writer: a second of a flow of 4000 datagrams a second.
const ROWS_IN_FLIGHT: usize = 4096;

/// The columns of a datagram flow's file.
const DATAGRAM_COLUMNS: [&str; 7] = [
    "t_s", "event", "sender", "receiver", "seq", "bytes", "sent_s",
];
/// The columns of a stream flow's file.
const STREAM_COLUMNS: [&str; 6] = ["t_s", "event", "sender", "receiver", "bytes", "reason"];

/// What happened to a datagram. The text form is the `event` column's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(super) enum DatagramEvent {
    /// The sender's kernel took it.
    #[strum(to_string = "sent")]
    Sent,
    /// The receiver got it.
    #[strum(to_string = "received")]
    Received,
}

impl TextForm for DatagramEvent {
    const WHAT: &'static str = "datagram event";
}

/// What happened to a stream. The text form is the `event` column's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(super) enum StreamEvent {
    /// A connection opened.
    #[strum(to_string = "connected")]
    Connected,
    /// A second's bytes arrived.
    #[strum(to_string = "received")]
    Received,
    /// A connection closed.
    #[strum(to_string = "closed")]
    Closed,
}

impl TextForm for StreamEvent {
    const WHAT: &'static str = "stream event";
}

/// A row of a flow's file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    /// Of a datagram flow.
    Datagram {
        /// When, from the run's t = 0.
        t: Duration,
        /// What happened.
        event: DatagramEvent,
        /// The sending node.
        sender: NodeId,
        /// The receiving node.
        receiver: NodeId,
        /// The datagram's sequence number.
        seq: u64,
        /// Its payload.
        bytes: u16,
        /// When it was sent, on a `received` row.
        sent: Option<Duration>,
    },
    /// Of a stream flow.
    Stream {
        /// When, from the run's t = 0.
        t: Duration,
        /// What happened.
        event: StreamEvent,
        /// The sending node.
        sender: NodeId,
        /// The receiving node.
        receiver: NodeId,
        /// The bytes of a `received` row's second.
        bytes: Option<u64>,
        /// Why a connection closed.
        reason: Option<&'static str>,
    },
}

/// A time from the run's t = 0, as the files write it: seconds to the microsecond.
#[derive(Debug, Clone, Copy)]
struct RunTime(Duration);

impl Serialize for RunTime {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!(
            "{}.{:06}",
            self.0.as_secs(),
            self.0.subsec_micros()
        ))
    }
}

/// A datagram flow's row as it is written.
#[derive(Debug, Serialize)]
struct DatagramRecord {
    t_s: RunTime,
    event: &'static str,
    sender: u8,
    receiver: u8,
    seq: u64,
    bytes: u16,
    sent_s: Option<RunTime>,
}

/// A stream flow's row as it is written.
#[derive(Debug, Serialize)]
struct StreamRecord {
    t_s: RunTime,
    event: &'static str,
    sender: u8,
    receiver: u8,
    bytes: Option<u64>,
    reason: Option<&'static str>,
}

/// What the flows send the writer.
#[derive(Debug)]
pub(super) enum Message {
    /// A row of a flow's file.
    Row(FlowIndex, Row),
    /// Write out what each file holds.
    Flush,
}

/// The flows' end of the channel to the writer.
#[derive(Debug, Clone)]
pub(super) struct Rows {
    sender: mpsc::Sender<Message>,
}

/// The writer went away: it failed, and its thread says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the rows' writer stopped")]
pub(super) struct WriterGone;

impl Rows {
    /// The flows' end of a channel whose other end the caller reads, as the writer would: for the
    /// tests, which read it on their paused clock.
    #[cfg(test)]
    pub(super) fn channel() -> (Self, mpsc::Receiver<Message>) {
        let (sender, receiver) = mpsc::channel(ROWS_IN_FLIGHT);
        (Self { sender }, receiver)
    }

    /// Hands `row` of `flow` to the writer, waiting while the channel is full.
    #[expect(
        clippy::map_err_ignore,
        reason = "the error holds only the unsent row; the writer's thread says why it went"
    )]
    pub(super) async fn send(&self, flow: FlowIndex, row: Row) -> Result<(), WriterGone> {
        self.sender
            .send(Message::Row(flow, row))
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

/// The writer's thread: it ends once every [`Rows`] is dropped, having written every row.
#[derive(Debug)]
pub(super) struct Writer {
    thread: JoinHandle<Result<(), RowsError>>,
}

impl Writer {
    /// Waits until the writer has written every row and ended; blocks.
    pub(super) fn join(self) -> Result<(), RowsError> {
        self.thread
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    }
}

/// Makes each measured flow's file in `dir` with its header, and starts the writer's thread.
pub(super) fn start(dir: &Path, flows: &[FlowPlan]) -> Result<(Rows, Writer), RowsError> {
    let mut files = Vec::with_capacity(flows.len());
    for flow in flows {
        let Some(measure) = flow.measure() else {
            files.push(None);
            continue;
        };
        let path = dir.join(format!("{}.csv", flow.name()));
        let file = File::create_new(&path).map_err(|source| RowsError::Io {
            path: path.clone(),
            source,
        })?;
        let mut csv = csv::WriterBuilder::new()
            .has_headers(false)
            .from_writer(file);
        let header: &[&str] = match measure {
            Measure::Datagrams => &DATAGRAM_COLUMNS,
            Measure::Stream => &STREAM_COLUMNS,
        };
        csv.write_record(header).map_err(|source| RowsError::Csv {
            path: path.clone(),
            source,
        })?;
        files.push(Some((path, csv)));
    }
    let (sender, receiver) = mpsc::channel(ROWS_IN_FLIGHT);
    let thread = std::thread::Builder::new()
        .name("flow rows".to_owned())
        .spawn(move || write(receiver, files))
        .map_err(RowsError::Thread)?;
    Ok((Rows { sender }, Writer { thread }))
}

/// A flow's open file.
type FlowFile = (PathBuf, csv::Writer<File>);

/// Writes what comes over `receiver` into `files`, indexed by flow, until every sender is gone;
/// then writes out what each holds.
fn write(
    mut receiver: mpsc::Receiver<Message>,
    mut files: Vec<Option<FlowFile>>,
) -> Result<(), RowsError> {
    while let Some(message) = receiver.blocking_recv() {
        match message {
            Message::Row(flow, row) => {
                let index = usize::try_from(flow.get()).unwrap_or(usize::MAX);
                let Some(Some((path, csv))) = files.get_mut(index) else {
                    // Rows come only from measured flows, whose files exist.
                    continue;
                };
                let written = match row {
                    Row::Datagram {
                        t,
                        event,
                        sender,
                        receiver,
                        seq,
                        bytes,
                        sent,
                    } => csv.serialize(DatagramRecord {
                        t_s: RunTime(t),
                        event: event.into(),
                        sender: sender.get(),
                        receiver: receiver.get(),
                        seq,
                        bytes,
                        sent_s: sent.map(RunTime),
                    }),
                    Row::Stream {
                        t,
                        event,
                        sender,
                        receiver,
                        bytes,
                        reason,
                    } => csv.serialize(StreamRecord {
                        t_s: RunTime(t),
                        event: event.into(),
                        sender: sender.get(),
                        receiver: receiver.get(),
                        bytes,
                        reason,
                    }),
                };
                written.map_err(|source| RowsError::Csv {
                    path: path.clone(),
                    source,
                })?;
            }
            Message::Flush => flush(&mut files)?,
        }
    }
    flush(&mut files)
}

fn flush(files: &mut [Option<FlowFile>]) -> Result<(), RowsError> {
    for (path, csv) in files.iter_mut().flatten() {
        csv.flush().map_err(|source| RowsError::Io {
            path: path.clone(),
            source,
        })?;
    }
    Ok(())
}

/// Why the flows' rows cannot be written.
#[derive(Debug, Error)]
pub enum RowsError {
    /// A flow's file cannot be made or written out.
    #[error("{}", path.display())]
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: std::io::Error,
    },
    /// A row cannot be written to a flow's file.
    #[error("{}", path.display())]
    Csv {
        /// The file.
        path: PathBuf,
        /// Why.
        #[source]
        source: csv::Error,
    },
    /// The writer's thread cannot start.
    #[error("starting the rows' writer")]
    Thread(#[source] std::io::Error),
}

impl RowsError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Io { .. } | Self::Csv { .. } => "rows-failed",
            Self::Thread(_) => "thread",
        }
    }
}

#[cfg(test)]
mod tests;
