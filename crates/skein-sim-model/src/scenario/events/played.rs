// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What an event does, to what, as `events.csv` says it ([`Played`]): one mapping from the
//! scenario's [`Action`], which the events' writer writes and their reader reads back.

use skein_common::identity::NodeId;
use skein_common::radio::Band;
use thiserror::Error;

use super::{Action, EudChange, EventKind, LinkChangeKind, OnBands, PowerChange, UplinkChange};
use crate::ids::Link;

/// What an event does, to what: its [`Action`] without what `events.csv` leaves out (a degraded
/// link's attenuation, a jammer's power and length), which is what its row's columns hold for its
/// kind. The events' writer writes it ([`Self::of`], [`Self::columns`]) and their reader reads it
/// back ([`Self::read`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Played {
    /// A node's power: `node_down`, `node_up`, `crash`, `reboot`.
    Power {
        /// The node.
        node: NodeId,
        /// The change.
        change: PowerChange,
    },
    /// A radar pulse on a node's `mesh5` (`radar`), whose row names that band.
    Radar {
        /// The node.
        node: NodeId,
    },
    /// A gateway's WAN: `uplink_down`, `uplink_up`, `uplink_unreachable`.
    Uplink {
        /// The gateway.
        node: NodeId,
        /// The change.
        change: UplinkChange,
    },
    /// A node's EUD: `eud_attach`, `eud_detach`.
    Eud {
        /// The node.
        node: NodeId,
        /// The change.
        change: EudChange,
    },
    /// A link on the bands it acts on: `link_cut`, `link_restore`, `link_degrade`, `link_gray`.
    Link {
        /// The two nodes.
        link: Link,
        /// The change.
        change: LinkChangeKind,
        /// The bands: one, which its row names, or both.
        bands: OnBands,
    },
    /// A jammer's start near a node's receiver on one band (`jam_band`).
    Jam {
        /// The node whose receiver is jammed.
        node: NodeId,
        /// The band.
        band: Band,
    },
}

impl Played {
    /// What `action` does, to what.
    #[must_use]
    pub const fn of(action: Action) -> Self {
        match action {
            Action::Power { node, change } => Self::Power { node, change },
            Action::Radar { node } => Self::Radar { node },
            Action::Uplink { node, change } => Self::Uplink { node, change },
            Action::Eud { node, change } => Self::Eud { node, change },
            Action::Link {
                link,
                bands,
                change,
            } => Self::Link {
                link,
                change: change.kind(),
                bands,
            },
            Action::Jam { node, band, .. } => Self::Jam { node, band },
        }
    }

    /// Its row's `node`, `peer` and `band` columns, which [`Self::read`] reads back with its kind.
    #[must_use]
    pub const fn columns(self) -> (NodeId, Option<NodeId>, Option<Band>) {
        match self.on() {
            Acted::Node(node) => (node, None, self.band()),
            Acted::Link(link) => {
                let [a, b] = link.nodes();
                (a, Some(b), self.band())
            }
        }
    }

    /// What a row of `events.csv` says: its `kind`, its `node`, its `peer` and its `band`.
    ///
    /// # Errors
    /// [`PlayedError`] for columns an event of `kind` does not fill as the events' writer does.
    pub fn read(
        kind: EventKind,
        node: NodeId,
        peer: Option<NodeId>,
        band: Option<Band>,
    ) -> Result<Self, PlayedError> {
        let on_node = |played: Self| match (peer, band) {
            (None, None) => Ok(played),
            (Some(_), _) => Err(PlayedError::Peer(kind)),
            (None, Some(_)) => Err(PlayedError::Band(kind)),
        };
        let power = |change| on_node(Self::Power { node, change });
        let uplink = |change| on_node(Self::Uplink { node, change });
        let eud = |change| on_node(Self::Eud { node, change });
        let link = |change| {
            let peer = peer.ok_or(PlayedError::NoPeer(kind))?;
            let link = Link::new(node, peer).ok_or(PlayedError::NotALink(node))?;
            let bands = band.map_or(OnBands::Both, OnBands::One);
            Ok(Self::Link {
                link,
                change,
                bands,
            })
        };
        match kind {
            EventKind::NodeDown => power(PowerChange::Down),
            EventKind::NodeUp => power(PowerChange::Up),
            EventKind::Crash => power(PowerChange::Crash),
            EventKind::Reboot => power(PowerChange::Reboot),
            EventKind::Radar => match (peer, band) {
                (None, Some(Band::Mesh5)) => Ok(Self::Radar { node }),
                (Some(_), _) => Err(PlayedError::Peer(kind)),
                (None, Some(Band::Mesh24) | None) => Err(PlayedError::NotMesh5),
            },
            EventKind::UplinkDown => uplink(UplinkChange::Down),
            EventKind::UplinkUp => uplink(UplinkChange::Up),
            EventKind::UplinkUnreachable => uplink(UplinkChange::Unreachable),
            EventKind::EudAttach => eud(EudChange::Attach),
            EventKind::EudDetach => eud(EudChange::Detach),
            EventKind::LinkCut => link(LinkChangeKind::Cut),
            EventKind::LinkRestore => link(LinkChangeKind::Restore),
            EventKind::LinkDegrade => link(LinkChangeKind::Degrade),
            EventKind::LinkGray => link(LinkChangeKind::Gray),
            EventKind::JamBand => match (peer, band) {
                (None, Some(band)) => Ok(Self::Jam { node, band }),
                (Some(_), _) => Err(PlayedError::Peer(kind)),
                (None, None) => Err(PlayedError::NoBand(kind)),
            },
        }
    }

    /// Its kind.
    #[must_use]
    pub const fn kind(self) -> EventKind {
        match self {
            Self::Power { change, .. } => match change {
                PowerChange::Down => EventKind::NodeDown,
                PowerChange::Up => EventKind::NodeUp,
                PowerChange::Crash => EventKind::Crash,
                PowerChange::Reboot => EventKind::Reboot,
            },
            Self::Radar { .. } => EventKind::Radar,
            Self::Uplink { change, .. } => match change {
                UplinkChange::Down => EventKind::UplinkDown,
                UplinkChange::Up => EventKind::UplinkUp,
                UplinkChange::Unreachable => EventKind::UplinkUnreachable,
            },
            Self::Eud { change, .. } => match change {
                EudChange::Attach => EventKind::EudAttach,
                EudChange::Detach => EventKind::EudDetach,
            },
            Self::Link { change, .. } => change.event(),
            Self::Jam { .. } => EventKind::JamBand,
        }
    }

    /// The node or link it acted on.
    #[must_use]
    pub const fn on(self) -> Acted {
        match self {
            Self::Power { node, .. }
            | Self::Radar { node }
            | Self::Uplink { node, .. }
            | Self::Eud { node, .. }
            | Self::Jam { node, .. } => Acted::Node(node),
            Self::Link { link, .. } => Acted::Link(link),
        }
    }

    /// Its band, if it acted on one band alone.
    #[must_use]
    pub const fn band(self) -> Option<Band> {
        match self {
            Self::Radar { .. } => Some(Band::Mesh5),
            Self::Link {
                bands: OnBands::One(band),
                ..
            }
            | Self::Jam { band, .. } => Some(band),
            Self::Power { .. }
            | Self::Uplink { .. }
            | Self::Eud { .. }
            | Self::Link {
                bands: OnBands::Both,
                ..
            } => None,
        }
    }
}

/// A row of `events.csv` whose columns its kind of event does not fill so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PlayedError {
    /// A link event without its link's other node.
    #[error("{0} without its peer")]
    NoPeer(EventKind),
    /// A link from a node to itself.
    #[error("a link from node {0} to itself")]
    NotALink(NodeId),
    /// A peer on an event of a node.
    #[error("{0} with a peer: it acts on a node")]
    Peer(EventKind),
    /// A band on an event of a node's power, uplink or EUD.
    #[error("{0} with a band: it acts on both")]
    Band(EventKind),
    /// A jammer without its band.
    #[error("{0} without its band")]
    NoBand(EventKind),
    /// A radar on another band than `mesh5`, or on none.
    #[error("a radar off mesh5")]
    NotMesh5,
}

/// What an event acted on: a link's two nodes for a link event, else its node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acted {
    /// A node.
    Node(NodeId),
    /// A link.
    Link(Link),
}

impl From<Action> for Played {
    fn from(action: Action) -> Self {
        Self::of(action)
    }
}

#[cfg(test)]
mod tests;
