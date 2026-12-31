// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a run measured, as its directory's files say it (08 §2.6): the testbed writes these
//! records, and [`verdict`](crate::verdict) judges a run's asserts by them (ADR-127). Times
//! are from the run's t = 0.
//!
//! - **Flows** (ADR-110): a datagram flow's rows ([`Datagram`]), a stream flow's seconds
//!   ([`StreamSecond`]), a session flow's sessions ([`Session`], ADR-126).
//! - **Airtime** (ADR-112, ADR-113, ADR-134): each band's second of `channel.csv`
//!   ([`ChannelSecond`]), and its frames and airtime by transmitter and category of `airtime.csv`
//!   ([`AirtimeSample`]).
//! - **Interfaces and stations** (ADR-111): each node's mesh interfaces with their channels, and
//!   their stations, each dump ([`InterfaceSample`], [`StationSample`]).
//! - **Routes** (ADR-111): each node's best route to each originator, each second, of
//!   `originators.csv` ([`RouteSample`]).
//! - **Events** (ADR-111): each event as played, with what it acted on ([`PlayedEvent`]).

use std::collections::BTreeMap;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::{Band, Khz, PeerLink};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use crate::ids::Link;
use crate::scenario::{EventKind, FlowName};
use crate::units::Percent;

pub use crate::airtime::{AirtimeCategory, AirtimeShare};

/// A row of a datagram flow's file: a datagram sent, or one a receiver got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Datagram {
    /// When it was sent or received.
    pub t: Duration,
    /// What happened, and to whom.
    pub event: DatagramEvent,
    /// The sending node.
    pub sender: NodeId,
    /// Its sequence number among its sender's in the flow, from 0.
    pub seq: u64,
    /// Its payload.
    pub bytes: u16,
}

/// What happened to a datagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(DatagramEventKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`DatagramEvent`]. The text form is the `event` column's."
)]
pub enum DatagramEvent {
    /// The sender's kernel took it.
    #[strum_discriminants(strum(to_string = "sent"))]
    Sent {
        /// Whom it is for.
        to: Destination,
    },
    /// A receiver got it.
    #[strum_discriminants(strum(to_string = "received"))]
    Received {
        /// The receiver's node.
        by: NodeId,
        /// When it was sent, as its header says.
        sent: Duration,
    },
}

impl DatagramEvent {
    /// Its kind, which the `event` column names.
    #[must_use]
    pub fn kind(self) -> DatagramEventKind {
        self.into()
    }

    /// The node in the `receiver` column: the one it is for or the one that got it, or none for a
    /// datagram sent to a group or to the subnet's broadcast address.
    #[must_use]
    pub const fn receiver(self) -> Option<NodeId> {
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
pub enum Destination {
    /// A node's EUD.
    Node(NodeId),
    /// Every receiver of the flow: a multicast group's (ADR-121), or every other EUD for a
    /// datagram to the subnet's broadcast address (ADR-140).
    Group,
}

impl TextForm for DatagramEventKind {
    const WHAT: &'static str = "datagram event";
}

/// A second of a stream flow, as its `received` row says it: the bytes of the second that ends
/// at `t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamSecond {
    /// When the second ended.
    pub t: Duration,
    /// The bytes received in it.
    pub bytes: u64,
}

/// Why a TLS session failed (ADR-126): every `outcome` but `completed` ([`SessionEnd::COMPLETED`]).
/// The text form is the `outcome` column's, a stable label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum SessionFailure {
    /// The connection did not open in time.
    #[strum(to_string = "connect-timeout")]
    ConnectTimeout,
    /// The handshake did not end in time.
    #[strum(to_string = "handshake-timeout")]
    HandshakeTimeout,
    /// The request or the response did not get through in time.
    #[strum(to_string = "transfer-timeout")]
    TransferTimeout,
    /// The server's certificate was refused.
    #[strum(to_string = "bad-certificate")]
    BadCertificate,
    /// The server sent an alert.
    #[strum(to_string = "tls-alert")]
    TlsAlert,
    /// Any other TLS failure.
    #[strum(to_string = "tls-error")]
    TlsError,
    /// The connection closed without the server's `close_notify`.
    #[strum(to_string = "truncated")]
    Truncated,
    /// The response ended cleanly at another length than the flow's.
    #[strum(to_string = "wrong-length")]
    WrongLength,
    /// [`std::io::ErrorKind::ConnectionRefused`].
    #[strum(to_string = "refused")]
    Refused,
    /// [`std::io::ErrorKind::ConnectionReset`].
    #[strum(to_string = "reset")]
    Reset,
    /// [`std::io::ErrorKind::ConnectionAborted`].
    #[strum(to_string = "aborted")]
    Aborted,
    /// [`std::io::ErrorKind::BrokenPipe`].
    #[strum(to_string = "broken-pipe")]
    BrokenPipe,
    /// [`std::io::ErrorKind::HostUnreachable`].
    #[strum(to_string = "host-unreachable")]
    HostUnreachable,
    /// [`std::io::ErrorKind::NetworkUnreachable`].
    #[strum(to_string = "network-unreachable")]
    NetworkUnreachable,
    /// Any other kind of failure.
    #[strum(to_string = "io-error")]
    IoError,
}

impl TextForm for SessionFailure {
    const WHAT: &'static str = "session outcome";
}

/// When a session got through each step, from its start: all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answered {
    /// When the connection opened.
    pub connect: Duration,
    /// When the handshake ended.
    pub handshake: Duration,
    /// When the response's first byte arrived: the TTFB of RFC 9411.
    pub first_byte: Duration,
    /// When its last byte arrived: the TTLB.
    pub last_byte: Duration,
}

/// How far a session got, with when it got there, from its start: each step implies the ones
/// before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// No connection opened.
    Connecting,
    /// The connection opened, `connect` after the start.
    Connected {
        /// When the connection opened.
        connect: Duration,
    },
    /// The handshake ended too.
    Handshaken {
        /// When the connection opened.
        connect: Duration,
        /// When the handshake ended.
        handshake: Duration,
    },
    /// Some of the response arrived too.
    Answered(Answered),
}

impl Progress {
    /// The four times of a session's row (`connect_s`, `handshake_s`, `ttfb_s`, `ttlb_s`), each
    /// `None` if the session did not get there.
    #[must_use]
    pub const fn times(self) -> [Option<Duration>; 4] {
        match self {
            Self::Connecting => [None; 4],
            Self::Connected { connect } => [Some(connect), None, None, None],
            Self::Handshaken { connect, handshake } => [Some(connect), Some(handshake), None, None],
            Self::Answered(Answered {
                connect,
                handshake,
                first_byte,
                last_byte,
            }) => [
                Some(connect),
                Some(handshake),
                Some(first_byte),
                Some(last_byte),
            ],
        }
    }

    /// The progress of a row's four times; `None` if a time is there without the one before it,
    /// as no session reaches a step without the steps before.
    #[must_use]
    pub const fn of_times(times: [Option<Duration>; 4]) -> Option<Self> {
        match times {
            [None, None, None, None] => Some(Self::Connecting),
            [Some(connect), None, None, None] => Some(Self::Connected { connect }),
            [Some(connect), Some(handshake), None, None] => {
                Some(Self::Handshaken { connect, handshake })
            }
            [
                Some(connect),
                Some(handshake),
                Some(first_byte),
                Some(last_byte),
            ] => Some(Self::Answered(Answered {
                connect,
                handshake,
                first_byte,
                last_byte,
            })),
            _ => None,
        }
    }
}

/// How a session ended: completed, which got it through every step, or failed somewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEnd {
    /// The whole response arrived, and the server's `close_notify` after it, in time.
    Completed(Answered),
    /// It did not.
    Failed {
        /// Why.
        failure: SessionFailure,
        /// How far it got.
        progress: Progress,
    },
}

impl SessionEnd {
    /// The `outcome` column's label of a completed session; a failed one's is its failure's.
    pub const COMPLETED: &'static str = "completed";

    /// The end a row says: its `outcome` and how far its times say it got.
    ///
    /// # Errors
    /// [`SessionEndError::Outcome`] for a label that is no outcome;
    /// [`SessionEndError::NotAnswered`] for a completed session without every time.
    pub fn read(outcome: &str, progress: Progress) -> Result<Self, SessionEndError> {
        if outcome == Self::COMPLETED {
            match progress {
                Progress::Answered(answered) => Ok(Self::Completed(answered)),
                Progress::Connecting | Progress::Connected { .. } | Progress::Handshaken { .. } => {
                    Err(SessionEndError::NotAnswered)
                }
            }
        } else {
            let failure = outcome.parse().map_err(SessionEndError::Outcome)?;
            Ok(Self::Failed { failure, progress })
        }
    }

    /// The `outcome` column's label.
    #[must_use]
    pub fn outcome(self) -> &'static str {
        match self {
            Self::Completed(_) => Self::COMPLETED,
            Self::Failed { failure, .. } => failure.into(),
        }
    }

    /// How far it got.
    #[must_use]
    pub const fn progress(self) -> Progress {
        match self {
            Self::Completed(answered) => Progress::Answered(answered),
            Self::Failed { progress, .. } => progress,
        }
    }

    /// Whether it completed: a completion rate's sample.
    #[must_use]
    pub const fn is_completed(self) -> bool {
        matches!(self, Self::Completed(_))
    }
}

/// A row's `outcome` and times that no session ends with.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SessionEndError {
    /// A label that is neither `completed` nor a failure's.
    #[error(transparent)]
    Outcome(UnknownName),
    /// `completed`, without every step's time.
    #[error("a completed session without every step's time")]
    NotAnswered,
}

/// A session as its row says it: its number, when it started, how it ended and how far it got,
/// the response's bytes that arrived and the connection's segment size at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    /// Its number in the flow, from 0.
    pub number: u32,
    /// When it started.
    pub started: Duration,
    /// How it ended, and how far it got.
    pub end: SessionEnd,
    /// The response's bytes that arrived.
    pub bytes: u64,
    /// The connection's segment size at the end, if it had a connection.
    pub mss: Option<u16>,
}

/// A band's second of `channel.csv`: its busy time, control traffic and floods, each as a share
/// of the second in percent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelSecond {
    /// When the second started.
    pub t: Duration,
    /// The band.
    pub band: Band,
    /// The medium's busy time.
    pub busy_pct: Percent,
    /// The control traffic's airtime (REQ-NET-06).
    pub control_pct: Percent,
    /// The floods' airtime, beside it (ADR-113).
    pub flood_pct: Percent,
}

/// A row of `interfaces.csv`: `node`'s mesh interface on `band` at the dump that answered at `t`,
/// on a channel, whose primary frequency it gives, or on none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterfaceSample {
    /// When the node's dump answered.
    pub t: Duration,
    /// The node.
    pub node: NodeId,
    /// The interface's band.
    pub band: Band,
    /// Its primary channel's centre, if it is on a channel.
    pub frequency: Option<Khz>,
}

/// A row of `stations.csv`: a mesh station of `node`'s interface on `band`, at the dump of its
/// stations that answered at `t`, with its peer link's state if the kernel gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StationSample {
    /// When the dump answered.
    pub t: Duration,
    /// The node.
    pub node: NodeId,
    /// The interface's band.
    pub band: Band,
    /// The peer link's state.
    pub plink: Option<PeerLink>,
}

/// A row of `airtime.csv`: a band's frames of a category from a transmitter in the second that
/// starts at `t`, and the airtime they kept the medium.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AirtimeSample {
    /// When the second started.
    pub t: Duration,
    /// The band.
    pub band: Band,
    /// The transmitting node, if the address is a node's.
    pub node: Option<NodeId>,
    /// The frames' category.
    pub category: AirtimeCategory,
    /// How many frames.
    pub frames: u64,
    /// Their airtime, to the µs.
    pub airtime: Duration,
}

/// A row of `originators.csv`: `node`'s best route to `originator`, as the dump that answered at
/// `t` gave it. Every row of one dump has its time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteSample {
    /// When the node's dump answered.
    pub t: Duration,
    /// The node whose table it is.
    pub node: NodeId,
    /// The route's destination.
    pub originator: NodeId,
    /// The neighbour it goes through.
    pub next_hop: NodeId,
    /// The band of the interface it goes out of.
    pub band: Band,
}

/// An event as `events.csv` says it was played: its kind, when it started (its time in the
/// scenario, and how late it started), and what it acted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayedEvent {
    /// When it started.
    pub at: Duration,
    /// Its kind.
    pub kind: EventKind,
    /// The node or link it acted on.
    pub on: Acted,
    /// Its band, if it acted on one band alone.
    pub band: Option<Band>,
}

/// What an event acted on: a link's two nodes for a link event, else its node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acted {
    /// A node.
    Node(NodeId),
    /// A link.
    Link(Link),
}

/// A flow's file, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowRecords {
    /// A datagram flow's rows.
    Datagrams(Vec<Datagram>),
    /// A stream flow's `received` seconds.
    Stream(Vec<StreamSecond>),
    /// A session flow's sessions.
    Sessions(Vec<Session>),
}

/// What a run measured that its asserts need: when its measurements end, the files of the flows
/// they name, the airtime's seconds and the events as played.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Measurements {
    /// When the measurements end: the run's duration, or when it was stopped.
    pub end: Duration,
    /// The flows' files, by flow.
    pub flows: BTreeMap<FlowName, FlowRecords>,
    /// `channel.csv`'s rows.
    pub channel: Vec<ChannelSecond>,
    /// `originators.csv`'s rows.
    pub routes: Vec<RouteSample>,
    /// `interfaces.csv`'s rows.
    pub interfaces: Vec<InterfaceSample>,
    /// `stations.csv`'s rows.
    pub stations: Vec<StationSample>,
    /// `airtime.csv`'s rows.
    pub airtime: Vec<AirtimeSample>,
    /// `events.csv`'s events.
    pub events: Vec<PlayedEvent>,
}

/// A file of the run's `metrics/` (ADR-111, ADR-112): one of the records of [`Measurements`] that
/// a metric's samples may come from besides its flow's file and the events, which every judgement
/// reads. [`Metric::reads`](crate::scenario::Metric::reads) names those of each metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, VariantArray)]
pub enum MetricsFile {
    /// `channel.csv`: [`Measurements::channel`].
    Channel,
    /// `airtime.csv`: [`Measurements::airtime`].
    Airtime,
    /// `originators.csv`: [`Measurements::routes`].
    Routes,
    /// `interfaces.csv`: [`Measurements::interfaces`].
    Interfaces,
    /// `stations.csv`: [`Measurements::stations`].
    Stations,
}

#[cfg(test)]
mod tests;
