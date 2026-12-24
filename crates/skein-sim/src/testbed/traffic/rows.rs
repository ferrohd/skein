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
//!
//! The flows hand their rows to a writer ([`crate::testbed::csv`]), and ask it each second to write
//! them out.

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use serde::Serialize;
use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use super::{FlowPlan, Measure};
use crate::testbed::csv::{self, CsvError, FileSpec, Record, RunTime, Sink, Writer};

/// The columns of a datagram flow's file.
const DATAGRAM_COLUMNS: [&str; 7] = [
    "t_s", "event", "sender", "receiver", "seq", "bytes", "sent_s",
];
/// The columns of a stream flow's file.
const STREAM_COLUMNS: [&str; 6] = ["t_s", "event", "sender", "receiver", "bytes", "reason"];

/// What happened to a datagram, with what its row says of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DatagramEvent {
    /// The sender's kernel took it, for `to`.
    Sent {
        /// Whom it is for.
        to: Destination,
    },
    /// A receiver got it.
    Received {
        /// The receiver's node.
        by: NodeId,
        /// When it was sent, from the run's t = 0, as its header says.
        sent: Duration,
    },
}

impl DatagramEvent {
    /// Its kind, which the `event` column names.
    pub(super) const fn kind(self) -> DatagramEventKind {
        match self {
            Self::Sent { .. } => DatagramEventKind::Sent,
            Self::Received { .. } => DatagramEventKind::Received,
        }
    }

    /// The node in the `receiver` column: the one it is for or the one that got it, or none for a
    /// datagram sent to a group.
    pub(super) const fn receiver(self) -> Option<NodeId> {
        match self {
            Self::Sent {
                to: Destination::Node(node),
            }
            | Self::Received { by: node, .. } => Some(node),
            Self::Sent {
                to: Destination::Group,
            } => None,
        }
    }
}

/// Whom a datagram is sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Destination {
    /// A node's EUD.
    Node(NodeId),
    /// A multicast group: every receiver of the flow (ADR-121).
    Group,
}

/// The kind of a [`DatagramEvent`]. The text form is the `event` column's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(super) enum DatagramEventKind {
    /// [`DatagramEvent::Sent`].
    #[strum(to_string = "sent")]
    Sent,
    /// [`DatagramEvent::Received`].
    #[strum(to_string = "received")]
    Received,
}

impl TextForm for DatagramEventKind {
    const WHAT: &'static str = "datagram event";
}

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
}

/// A datagram flow's row as it is written.
#[derive(Debug, Serialize)]
struct DatagramRecord {
    t_s: RunTime,
    event: &'static str,
    sender: u8,
    receiver: Option<u8>,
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
            } => csv.serialize(DatagramRecord {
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
                csv.serialize(StreamRecord {
                    t_s: RunTime(t),
                    event: event.kind().into(),
                    sender: sender.get(),
                    receiver: receiver.get(),
                    bytes,
                    reason,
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
                path: dir.join(format!("{}.csv", flow.name())),
                columns: match measure {
                    Measure::Datagrams => &DATAGRAM_COLUMNS,
                    Measure::Stream => &STREAM_COLUMNS,
                },
            })
        })
        .collect();
    csv::start("flow rows", &files)
}

#[cfg(test)]
mod tests;
