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
use skein_common::regulatory::{Band, Khz};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};

use crate::ids::Link;
use crate::scenario::{EventKind, FlowName};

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

/// How a TLS session ended (ADR-126). The text form is the `outcome` column's, a stable label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum SessionOutcome {
    /// The whole response arrived, and the server's `close_notify` after it, in time.
    #[strum(to_string = "completed")]
    Completed,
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

impl TextForm for SessionOutcome {
    const WHAT: &'static str = "session outcome";
}

impl SessionOutcome {
    /// Whether the session completed, [`Self::Completed`]; every other outcome says why it failed.
    /// A `bool`, not an outcome with a reason: the outcome is the reason, and a completion rate's
    /// samples are yes or no ([`Samples::Rate`](crate::verdict::Samples::Rate)).
    #[must_use]
    pub const fn is_completed(self) -> bool {
        match self {
            Self::Completed => true,
            Self::ConnectTimeout
            | Self::HandshakeTimeout
            | Self::TransferTimeout
            | Self::BadCertificate
            | Self::TlsAlert
            | Self::TlsError
            | Self::Truncated
            | Self::WrongLength
            | Self::Refused
            | Self::Reset
            | Self::Aborted
            | Self::BrokenPipe
            | Self::HostUnreachable
            | Self::NetworkUnreachable
            | Self::IoError => false,
        }
    }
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
    Answered {
        /// When the connection opened.
        connect: Duration,
        /// When the handshake ended.
        handshake: Duration,
        /// When its first byte arrived: the TTFB of RFC 9411.
        first_byte: Duration,
        /// When its last byte arrived: the TTLB.
        last_byte: Duration,
    },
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
            Self::Answered {
                connect,
                handshake,
                first_byte,
                last_byte,
            } => [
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
            ] => Some(Self::Answered {
                connect,
                handshake,
                first_byte,
                last_byte,
            }),
            _ => None,
        }
    }
}

/// A session as its row says it: its number, how it ended and how far it got, when it started,
/// the response's bytes that arrived and the connection's segment size at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    /// Its number in the flow, from 0.
    pub number: u32,
    /// How it ended.
    pub outcome: SessionOutcome,
    /// When it started.
    pub started: Duration,
    /// How far it got.
    pub progress: Progress,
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
    pub busy_pct: f64,
    /// The control traffic's airtime (REQ-NET-06).
    pub control_pct: f64,
    /// The floods' airtime, beside it (ADR-113).
    pub flood_pct: f64,
}

/// What a frame's airtime counts as (ADR-112, ADR-113, ADR-134, ADR-172). The text form is
/// `airtime.csv`'s `category`.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(try_from = "String")]
pub enum AirtimeCategory {
    /// A beacon.
    #[strum(to_string = "beacon")]
    Beacon,
    /// Mesh peering: SAE's authentication frames and the self-protected action frames (peering
    /// open, confirm and close, the mesh group key).
    #[strum(to_string = "peering")]
    Peering,
    /// Any other management frame.
    #[strum(to_string = "management")]
    Management,
    /// batman-adv's ELP to a group.
    #[strum(to_string = "elp")]
    Elp,
    /// batman-adv's ELP probe to one neighbour: an ELP padded to 200 bytes.
    #[strum(to_string = "elp-probe")]
    ElpProbe,
    /// batman-adv's originator messages.
    #[strum(to_string = "ogm")]
    Ogm,
    /// The gossip (04 §14) in batman-adv's multicast packet, with its destinations.
    #[strum(to_string = "gossip")]
    Gossip,
    /// A unicast copy of a gossip packet, one to each of its destinations.
    #[strum(to_string = "gossip-copy")]
    GossipCopy,
    /// The gossip in a batman-adv broadcast: each of its 3 sends on a wireless interface.
    #[strum(to_string = "gossip-flood")]
    GossipFlood,
    /// A batman-adv broadcast: each of its 3 sends on a wireless interface.
    #[strum(to_string = "flood")]
    Flood,
    /// A packet to a group in batman-adv's multicast packet, with its destinations.
    #[strum(to_string = "multicast")]
    Multicast,
    /// A unicast copy of a packet to a group, one to each of its destinations.
    #[strum(to_string = "multicast-copy")]
    MulticastCopy,
    /// A packet to one station: batman-adv's unicast packets.
    #[strum(to_string = "data")]
    Data,
    /// A fragment of a batman-adv unicast packet too large for its hop (`BATADV_UNICAST_FRAG`).
    #[strum(to_string = "fragment")]
    Fragment,
    /// Any other batman-adv packet: ICMP, unicast TVLVs (translation tables, roaming), DAT.
    #[strum(to_string = "batman-other")]
    BatmanOther,
    /// A data frame that is not batman-adv's: another `EtherType`.
    #[strum(to_string = "non-batman")]
    NonBatman,
    /// A protected data frame no key of its transmitter decrypts, or whose transmitter is no
    /// node's radio.
    #[strum(to_string = "undecrypted")]
    Undecrypted,
    /// A control frame, or a data frame without data.
    #[strum(to_string = "other")]
    Other,
}

impl TextForm for AirtimeCategory {
    const WHAT: &'static str = "airtime category";
}

impl TryFrom<String> for AirtimeCategory {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// The share of a band's airtime a category counts in (ADR-113): `channel.csv`'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirtimeShare {
    /// Control traffic (REQ-NET-06): beacons and peering, ELP and its probes, OGMs, gossip in any
    /// batman-adv packet (ADR-172).
    Control,
    /// batman-adv's floods, beside the control share (T11).
    Flood,
    /// The rest.
    Rest,
}

impl AirtimeCategory {
    /// The share the category counts in.
    #[must_use]
    pub const fn share(self) -> AirtimeShare {
        match self {
            Self::Beacon
            | Self::Peering
            | Self::Elp
            | Self::ElpProbe
            | Self::Ogm
            | Self::Gossip
            | Self::GossipCopy
            | Self::GossipFlood => AirtimeShare::Control,
            Self::Flood => AirtimeShare::Flood,
            Self::Management
            | Self::Multicast
            | Self::MulticastCopy
            | Self::Data
            | Self::Fragment
            | Self::BatmanOther
            | Self::NonBatman
            | Self::Undecrypted
            | Self::Other => AirtimeShare::Rest,
        }
    }
}

/// A mesh peer link's state (802.11s's mesh peering management), as nl80211 reports it. The text
/// form is `iw`'s, and `stations.csv`'s `plink`.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PeerLink {
    /// No link yet.
    #[strum(to_string = "LISTEN")]
    Listen,
    /// An open frame sent.
    #[strum(to_string = "OPN_SNT")]
    OpenSent,
    /// An open frame received.
    #[strum(to_string = "OPN_RCVD")]
    OpenReceived,
    /// A confirm frame received.
    #[strum(to_string = "CNF_RCVD")]
    ConfirmReceived,
    /// Established.
    #[strum(to_string = "ESTAB")]
    Established,
    /// Closing.
    #[strum(to_string = "HOLDING")]
    Holding,
    /// Blocked.
    #[strum(to_string = "BLOCKED")]
    Blocked,
}

impl TextForm for PeerLink {
    const WHAT: &'static str = "peer link state";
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

#[cfg(test)]
mod tests;
