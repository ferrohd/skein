// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the testbed builds for a run (ADR-093): every name and address follows from a node's ID, so
//! the plan holds node IDs and derives the rest.

use std::fmt;

use skein_common::config::NodeId;
use skein_common::identity::{MacAddress, MacRole};
use skein_common::regulatory::Band;

use crate::scenario::{EudLink, Run};

/// The prefix of every name skein-sim gives in simhost (ADR-093), so it finds what an earlier run
/// left.
const PREFIX: &str = "skein-";
/// The suffix of a node's EUD namespace.
const EUD_SUFFIX: &str = "-eud";

/// The node's end of its EUD link: its EUD port, as on hardware (04 §9).
pub const NODE_EUD_PORT: &str = "usb0";
/// The EUD's end of the link, in the EUD's namespace (ADR-093).
pub const EUD_INTERFACE: &str = "eth0";

/// The radios of a run, their namespaces and EUD links: one [`NodeBed`] per node, in ID order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    nodes: Vec<NodeBed>,
}

impl Plan {
    /// The plan of `run`.
    #[must_use]
    pub fn of(run: &Run) -> Self {
        let nodes = run
            .nodes()
            .iter()
            .map(|(&id, node)| NodeBed {
                id,
                eud: node.eud().map(|eud| eud.link),
            })
            .collect();
        Self { nodes }
    }

    /// The nodes, in ID order.
    #[must_use]
    pub fn nodes(&self) -> &[NodeBed] {
        &self.nodes
    }

    /// A plan of these nodes, for tests that need no scenario.
    #[cfg(test)]
    pub(super) fn of_nodes(nodes: impl IntoIterator<Item = (NodeId, Option<EudLink>)>) -> Self {
        let mut nodes: Vec<NodeBed> = nodes
            .into_iter()
            .map(|(id, eud)| NodeBed { id, eud })
            .collect();
        nodes.sort_by_key(|node| node.id);
        Self { nodes }
    }
}

/// A node's part of the testbed: its namespace with two radios and, if it has an EUD, the EUD's
/// namespace and the link between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeBed {
    id: NodeId,
    /// Its EUD's link at the start, if it has an EUD.
    eud: Option<EudLink>,
}

impl NodeBed {
    /// The node.
    #[must_use]
    pub const fn id(self) -> NodeId {
        self.id
    }

    /// The namespace the node's container runs in.
    #[must_use]
    pub const fn netns(self) -> Netns {
        Netns::Node(self.id)
    }

    /// Its radios: `mesh24`, then `mesh5`.
    #[must_use]
    pub const fn radios(self) -> [Radio; 2] {
        [
            Radio::new(self.id, Band::Mesh24),
            Radio::new(self.id, Band::Mesh5),
        ]
    }

    /// Its EUD link, if it has an EUD.
    #[must_use]
    pub const fn eud_link(self) -> Option<EudVeth> {
        match self.eud {
            Some(link) => Some(EudVeth {
                node: self.id,
                link,
            }),
            None => None,
        }
    }

    /// The namespaces it needs: its own, then its EUD's.
    pub fn namespaces(self) -> impl Iterator<Item = Netns> {
        [Some(self.netns()), self.eud.map(|_| Netns::Eud(self.id))]
            .into_iter()
            .flatten()
    }
}

/// A network namespace skein-sim makes, at `/run/netns/<name>` as `ip netns` keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Netns {
    /// A node's: `skein-<N>`, where its radios, its EUD port and its container are.
    Node(NodeId),
    /// A node's EUD: `skein-<N>-eud`.
    Eud(NodeId),
}

impl Netns {
    /// The namespace named `name`, if skein-sim makes namespaces of that name: a leftover of an
    /// earlier run. Only the names [`Display`](fmt::Display) writes parse.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        let rest = name.strip_prefix(PREFIX)?;
        let (number, eud) = rest
            .strip_suffix(EUD_SUFFIX)
            .map_or((rest, false), |number| (number, true));
        let id = canonical_node_id(number)?;
        Some(if eud { Self::Eud(id) } else { Self::Node(id) })
    }
}

impl fmt::Display for Netns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node(id) => write!(f, "{PREFIX}{id}"),
            Self::Eud(id) => write!(f, "{PREFIX}{id}{EUD_SUFFIX}"),
        }
    }
}

/// `text` as a node ID if it is one written the way [`NodeId`] displays it (no sign, no leading
/// zero), so a parsed name displays as itself.
fn canonical_node_id(text: &str) -> Option<NodeId> {
    let first = text.bytes().next()?;
    if first == b'0' || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().and_then(NodeId::new)
}

/// A node's radio for one band (ADR-093): an hwsim radio named `skein-<N>-<band>` whose
/// permanent address is the band's 04 §9 MAC, which tells the node which band the radio is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Radio {
    node: NodeId,
    band: Band,
}

impl Radio {
    /// Node `node`'s radio for `band`.
    #[must_use]
    pub const fn new(node: NodeId, band: Band) -> Self {
        Self { node, band }
    }

    /// The node.
    #[must_use]
    pub const fn node(self) -> NodeId {
        self.node
    }

    /// The band.
    #[must_use]
    pub const fn band(self) -> Band {
        self.band
    }

    /// Its permanent address: the band's 04 §9 MAC, `02:73:00:NN:00:24` or `02:73:00:NN:00:05`.
    #[must_use]
    pub const fn address(self) -> MacAddress {
        self.node.mac(match self.band {
            Band::Mesh24 => MacRole::Mesh24,
            Band::Mesh5 => MacRole::Mesh5,
        })
    }
}

/// The radio's wiphy name.
impl fmt::Display for Radio {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{PREFIX}{}-{}", self.node, self.band)
    }
}

/// A node's EUD link (08 §2.1): a veth pair from the node's EUD port to the EUD's namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EudVeth {
    node: NodeId,
    link: EudLink,
}

impl EudVeth {
    /// The node.
    #[must_use]
    pub const fn node(self) -> NodeId {
        self.node
    }

    /// The node's end, [`NODE_EUD_PORT`]: in the node's namespace, with the address of the EUD
    /// port's device side (04 §9).
    #[must_use]
    pub const fn node_end(self) -> VethEnd {
        VethEnd {
            netns: Netns::Node(self.node),
            name: NODE_EUD_PORT,
            address: self.node.mac(MacRole::UsbDevice),
            up: false,
        }
    }

    /// The EUD's end, [`EUD_INTERFACE`]: in the EUD's namespace, with the address a node gives the
    /// EUD when it has no EEPROM to read one from, as the simulator has none (04 §9, ADR-070 D6).
    /// It is up while the EUD is attached, so the node's port has a carrier exactly then.
    #[must_use]
    pub const fn eud_end(self) -> VethEnd {
        VethEnd {
            netns: Netns::Eud(self.node),
            name: EUD_INTERFACE,
            address: self.node.mac(MacRole::UsbHostFallback),
            up: matches!(self.link, EudLink::Attached),
        }
    }
}

/// One end of a veth pair, as it is created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VethEnd {
    /// The namespace it is created in.
    pub netns: Netns,
    /// Its interface name.
    pub name: &'static str,
    /// Its address.
    pub address: MacAddress,
    /// Whether it is brought up once made; the node's own end is left to the node.
    pub up: bool,
}

#[cfg(test)]
mod tests;
