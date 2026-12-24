// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the flows measured, as CSV (ADR-110): one file per flow, `<name>.csv` in the run's
//! `flows/`, made with its header when the run starts. Times are seconds from the run's t = 0, to
//! the microsecond; nodes are node IDs.
//!
//! - **Datagram flows** (`probe`, UDP `bulk`, `cot`, `geochat`, `ptt`):
//!   `t_s,event,sender,receiver,seq,bytes,sent_s`, a row for each datagram `sent` and each
//!   `received`, by each receiver; `seq` counts the sender's datagrams in the flow, from 0;
//!   `sent_s` is when a received datagram was sent, as its header says, and empty on a `sent` row,
//!   as is the receiver of one sent to a multicast group (ADR-121). A datagram the sender's kernel
//!   refused (its EUD unplugged) has no row: it was never sent.
//! - **Stream flows** (TCP `bulk`): `t_s,event,sender,receiver,bytes,reason`: `connected` when a
//!   connection opens, `received` each second with the bytes of that second, `closed` with why.
//! - **Session flows** (`tcp_tls`, ADR-126): a row per session when it ends,
//!   `t_s,sender,receiver,session,outcome,started_s,connect_s,handshake_s,ttfb_s,ttlb_s,bytes,mss`:
//!   the sender is the client, `session` counts the flow's sessions from 0, `outcome` is
//!   `completed` or why not (`SessionOutcome`). The four times are from the session's start, as
//!   RFC 9411 times TTFB and TTLB from the SYN: the connection open, the handshake done, the
//!   response's first byte and its last, each empty if the session never got there. `bytes` is
//!   the response's that arrived, and `mss` the connection's segment size when the session ended
//!   (`TCP_MAXSEG`), empty without a connection.
//!
//! The flows hand their rows to a writer ([`crate::testbed::csv`]), and ask it each second to write
//! them out. [`read`] reads a flow's file back into the model's records, for the run's asserts
//! (ADR-127), with the columns and the records it was written with.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use skein_sim_model::records::{Datagram, FlowRecords, StreamSecond};
pub(super) use skein_sim_model::records::{
    DatagramEvent, DatagramEventKind, Destination, Progress, Session, SessionOutcome,
};
use skein_sim_model::scenario::FlowName;

use super::{FlowPlan, Measure};
use crate::testbed::csv::{
    self, CsvError, FileSpec, ReadError, Record, RowProblem, RunTime, Sink, Writer, node,
};

/// The columns of a datagram flow's file.
const DATAGRAM_COLUMNS: [&str; 7] = [
    "t_s", "event", "sender", "receiver", "seq", "bytes", "sent_s",
];
/// The columns of a stream flow's file.
const STREAM_COLUMNS: [&str; 6] = ["t_s", "event", "sender", "receiver", "bytes", "reason"];
/// The columns of a session flow's file.
const SESSION_COLUMNS: [&str; 12] = [
    "t_s",
    "sender",
    "receiver",
    "session",
    "outcome",
    "started_s",
    "connect_s",
    "handshake_s",
    "ttfb_s",
    "ttlb_s",
    "bytes",
    "mss",
];

/// What happened to a stream, with what its row says of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StreamEvent {
    /// A connection opened.
    Connected,
    /// A second's bytes arrived.
    Received {
        /// The bytes of that second.
        bytes: u64,
    },
    /// A connection closed, for this reason.
    Closed(CloseReason),
}

impl StreamEvent {
    /// Its kind, which the `event` column names.
    pub(super) const fn kind(self) -> StreamEventKind {
        match self {
            Self::Connected => StreamEventKind::Connected,
            Self::Received { .. } => StreamEventKind::Received,
            Self::Closed(_) => StreamEventKind::Closed,
        }
    }
}

/// The kind of a [`StreamEvent`]. The text form is the `event` column's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(super) enum StreamEventKind {
    /// [`StreamEvent::Connected`].
    #[strum(to_string = "connected")]
    Connected,
    /// [`StreamEvent::Received`].
    #[strum(to_string = "received")]
    Received,
    /// [`StreamEvent::Closed`].
    #[strum(to_string = "closed")]
    Closed,
}

impl TextForm for StreamEventKind {
    const WHAT: &'static str = "stream event";
}

/// Why a stream's connection closed: the flow's window ended, or a write failed, of this kind. The
/// text form is the `reason` column's, a stable label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(super) enum CloseReason {
    /// The flow's window closed: the sender shut the connection down cleanly.
    #[strum(to_string = "flow-ended")]
    FlowEnded,
    /// [`std::io::ErrorKind::ConnectionReset`].
    #[strum(to_string = "reset")]
    Reset,
    /// [`std::io::ErrorKind::ConnectionAborted`].
    #[strum(to_string = "aborted")]
    Aborted,
    /// [`std::io::ErrorKind::BrokenPipe`].
    #[strum(to_string = "broken-pipe")]
    BrokenPipe,
    /// [`std::io::ErrorKind::TimedOut`].
    #[strum(to_string = "timed-out")]
    TimedOut,
    /// [`std::io::ErrorKind::HostUnreachable`].
    #[strum(to_string = "host-unreachable")]
    HostUnreachable,
    /// [`std::io::ErrorKind::NetworkUnreachable`].
    #[strum(to_string = "network-unreachable")]
    NetworkUnreachable,
    /// [`std::io::ErrorKind::WriteZero`]: the peer takes no more bytes.
    #[strum(to_string = "closed-by-peer")]
    ClosedByPeer,
    /// Any other kind of failure.
    #[strum(to_string = "io-error")]
    IoError,
}

impl TextForm for CloseReason {
    const WHAT: &'static str = "close reason";
}

/// A row of a flow's file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    /// Of a datagram flow.
    Datagram {
        /// When, from the run's t = 0.
        t: Duration,
        /// What happened, and to whom.
        event: DatagramEvent,
        /// The sending node.
        sender: NodeId,
        /// The datagram's sequence number among its sender's.
        seq: u64,
        /// Its payload.
        bytes: u16,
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
    },
    /// Of a session flow: a session that ended.
    Session {
        /// When it ended, from the run's t = 0.
        t: Duration,
        /// The client's node.
        sender: NodeId,
        /// The server's node.
        receiver: NodeId,
        /// The session.
        session: Session,
    },
}

/// A datagram flow's row as it is written (`S`: `&'static str`) and read (`String`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DatagramRecord<S> {
    t_s: RunTime,
    event: S,
    sender: u8,
    receiver: Option<u8>,
    seq: u64,
    bytes: u16,
    sent_s: Option<RunTime>,
}

/// A stream flow's row as it is written and read.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StreamRecord<S> {
    t_s: RunTime,
    event: S,
    sender: u8,
    receiver: u8,
    bytes: Option<u64>,
    reason: Option<S>,
}

/// A session flow's row as it is written and read.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionRecord<S> {
    t_s: RunTime,
    sender: u8,
    receiver: u8,
    session: u32,
    outcome: S,
    started_s: RunTime,
    connect_s: Option<RunTime>,
    handshake_s: Option<RunTime>,
    ttfb_s: Option<RunTime>,
    ttlb_s: Option<RunTime>,
    bytes: u64,
    mss: Option<u16>,
}

/// The flows' end of the channel to their files' writer.
pub(super) type Rows = Sink<Row>;

impl Record for Row {
    fn write(&self, csv: &mut ::csv::Writer<File>) -> Result<(), ::csv::Error> {
        match *self {
            Self::Datagram {
                t,
                event,
                sender,
                seq,
                bytes,
            } => csv.serialize(DatagramRecord::<&str> {
                t_s: RunTime(t),
                event: event.kind().into(),
                sender: sender.get(),
                receiver: event.receiver().map(NodeId::get),
                seq,
                bytes,
                sent_s: match event {
                    DatagramEvent::Sent { .. } => None,
                    DatagramEvent::Received { sent, .. } => Some(RunTime(sent)),
                },
            }),
            Self::Stream {
                t,
                event,
                sender,
                receiver,
            } => {
                let (bytes, reason) = match event {
                    StreamEvent::Connected => (None, None),
                    StreamEvent::Received { bytes } => (Some(bytes), None),
                    StreamEvent::Closed(reason) => (None, Some(reason.into())),
                };
                csv.serialize(StreamRecord::<&str> {
                    t_s: RunTime(t),
                    event: event.kind().into(),
                    sender: sender.get(),
                    receiver: receiver.get(),
                    bytes,
                    reason,
                })
            }
            Self::Session {
                t,
                sender,
                receiver,
                session,
            } => {
                let [connected, handshaken, first_byte, last_byte] =
                    session.progress.times().map(|time| time.map(RunTime));
                csv.serialize(SessionRecord::<&str> {
                    t_s: RunTime(t),
                    sender: sender.get(),
                    receiver: receiver.get(),
                    session: session.number,
                    outcome: session.outcome.into(),
                    started_s: RunTime(session.started),
                    connect_s: connected,
                    handshake_s: handshaken,
                    ttfb_s: first_byte,
                    ttlb_s: last_byte,
                    bytes: session.bytes,
                    mss: session.mss,
                })
            }
        }
    }
}

/// Makes each measured flow's file in `dir` with its header, and starts their writer; a flow's
/// rows go to the file at its index.
pub(super) fn start(dir: &Path, flows: &[FlowPlan]) -> Result<(Rows, Writer), CsvError> {
    let files: Vec<Option<FileSpec>> = flows
        .iter()
        .map(|flow| {
            flow.measure().map(|measure| FileSpec {
                path: file(dir, flow.name()),
                columns: match measure {
                    Measure::Datagrams => &DATAGRAM_COLUMNS,
                    Measure::Stream => &STREAM_COLUMNS,
                    Measure::Sessions => &SESSION_COLUMNS,
                },
            })
        })
        .collect();
    csv::start("flow rows", &files)
}

/// Flow `name`'s file in `dir`.
fn file(dir: &Path, name: &FlowName) -> PathBuf {
    dir.join(format!("{name}.csv"))
}

/// Reads the file in `dir` of flow `name`, whose file holds `measure`: a datagram flow's rows, a
/// stream flow's `received` seconds or a session flow's sessions.
///
/// # Errors
/// [`ReadError`] if it cannot be read, or is not what such a flow writes.
pub(crate) fn read(
    dir: &Path,
    name: &FlowName,
    measure: Measure,
) -> Result<FlowRecords, ReadError> {
    let path = file(dir, name);
    match measure {
        Measure::Datagrams => csv::read(&path, &DATAGRAM_COLUMNS, |r| datagram(&r).map(Some))
            .map(FlowRecords::Datagrams),
        Measure::Stream => {
            csv::read(&path, &STREAM_COLUMNS, stream_second).map(FlowRecords::Stream)
        }
        Measure::Sessions => {
            csv::read(&path, &SESSION_COLUMNS, |r| session(&r).map(Some)).map(FlowRecords::Sessions)
        }
    }
}

/// What a datagram flow's row says.
fn datagram(record: &DatagramRecord<String>) -> Result<Datagram, RowProblem> {
    let event = match record.event.parse()? {
        DatagramEventKind::Sent => {
            if record.sent_s.is_some() {
                return Err(RowProblem::Extra("sent_s"));
            }
            DatagramEvent::Sent {
                to: record
                    .receiver
                    .map_or(Ok(Destination::Group), |n| node(n).map(Destination::Node))?,
            }
        }
        DatagramEventKind::Received => DatagramEvent::Received {
            by: node(record.receiver.ok_or(RowProblem::Missing("receiver"))?)?,
            sent: record.sent_s.ok_or(RowProblem::Missing("sent_s"))?.0,
        },
    };
    Ok(Datagram {
        t: record.t_s.0,
        event,
        sender: node(record.sender)?,
        seq: record.seq,
        bytes: record.bytes,
    })
}

/// The second a stream flow's `received` row says; nothing for a connection's opening or closing.
fn stream_second(record: StreamRecord<String>) -> Result<Option<StreamSecond>, RowProblem> {
    node(record.sender)?;
    node(record.receiver)?;
    let extra = |given: bool, column| {
        if given {
            Err(RowProblem::Extra(column))
        } else {
            Ok(())
        }
    };
    match record.event.parse()? {
        StreamEventKind::Connected => {
            extra(record.bytes.is_some(), "bytes")?;
            extra(record.reason.is_some(), "reason")?;
            Ok(None)
        }
        StreamEventKind::Received => {
            extra(record.reason.is_some(), "reason")?;
            let bytes = record.bytes.ok_or(RowProblem::Missing("bytes"))?;
            Ok(Some(StreamSecond {
                t: record.t_s.0,
                bytes,
            }))
        }
        StreamEventKind::Closed => {
            extra(record.bytes.is_some(), "bytes")?;
            let reason = record.reason.ok_or(RowProblem::Missing("reason"))?;
            reason.parse::<CloseReason>()?;
            Ok(None)
        }
    }
}

/// The session a session flow's row says.
fn session(record: &SessionRecord<String>) -> Result<Session, RowProblem> {
    node(record.sender)?;
    node(record.receiver)?;
    let times = [
        record.connect_s,
        record.handshake_s,
        record.ttfb_s,
        record.ttlb_s,
    ]
    .map(|time| time.map(|t| t.0));
    Ok(Session {
        number: record.session,
        outcome: record.outcome.parse()?,
        started: record.started_s.0,
        progress: Progress::of_times(times).ok_or(RowProblem::Progress)?,
        bytes: record.bytes,
        mss: record.mss,
    })
}

#[cfg(test)]
mod tests;
