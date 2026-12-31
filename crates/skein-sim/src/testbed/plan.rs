// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the testbed builds for a run (ADR-093, ADR-098): every name and address follows from a
//! node's ID, so the plan holds node IDs and derives the rest. Each node's container also gets its
//! `node.toml`, and every container boots the run's node system with the run's passphrase. The
//! links between the radios follow the run's link plan (ADR-105), and the run's events happen on
//! the testbed (ADR-107).

use std::fmt;
use std::net::Ipv4Addr;
use std::sync::Arc;

use skein_common::config::{NodeToml, Passphrase};
use skein_common::identity::{MESH_SUBNET, MacAddress, MacRole, NodeId};
use skein_common::radio::Band;
use skein_sim_model::ids::Seed;
use skein_sim_model::link::LinkPlan;
use skein_sim_model::scenario::{Eud, EudLink, Flow, ImageConfig, Run, Timeline};

use super::node_system::NodeSystem;

/// The prefix of every name skein-sim gives in simhost (ADR-093), so it finds what an earlier run
/// left.
const PREFIX: &str = "skein-";
/// The suffix of a node's EUD namespace.
const EUD_SUFFIX: &str = "-eud";

/// The node's end of its EUD link: its EUD port, as on hardware (04 §9).
pub(crate) const NODE_EUD_PORT: IfName = IfName::new("usb0");
/// The EUD's end of the link, in the EUD's namespace (ADR-093).
pub(crate) const EUD_INTERFACE: IfName = IfName::new("eth0");

/// `IFNAMSIZ` (`include/uapi/linux/if.h`): an interface name's bytes and their NUL.
const IFNAMSIZ: usize = 16;

/// A node's EUD's address until DHCP gives it one (S3.11, ADR-110): the first of the node's EUD
/// pool, `10.73.N.100` (04 §9), in the mesh subnet ([`MESH_SUBNET`]).
#[must_use]
pub(crate) const fn eud_address(node: NodeId) -> Ipv4Addr {
    node.eud_dhcp_pool().first()
}

/// What the testbed builds for a run: one [`NodeBed`] per node, in ID order, and what every
/// node's container boots with.
#[derive(Debug, Clone)]
pub struct Plan {
    nodes: Vec<NodeBed>,
    /// The system every container boots.
    system: NodeSystem,
    /// The run's mesh passphrase, the same on every node: held once, shared with the tasks that
    /// write it into the containers, and wiped once the last of them is dropped (ADR-115).
    passphrase: Arc<Passphrase>,
    /// The run's radios as the link budget sees them.
    links: LinkPlan,
    /// The run's events.
    events: Timeline,
    /// The run's flows.
    flows: Vec<Flow>,
    /// The run's seed, which its flows draw from (ADR-121).
    seed: Seed,
}

impl Plan {
    /// The plan of `run`, whose nodes boot `system` with `passphrase`, and whose radios' links
    /// follow the run's link plan with the node image's configuration `image`: every radio of it is
    /// one of the plan's nodes'.
    #[must_use]
    pub(crate) fn of(
        run: &Run,
        system: NodeSystem,
        passphrase: Passphrase,
        image: &ImageConfig,
    ) -> Self {
        let nodes = run
            .nodes()
            .iter()
            .map(|(&id, node)| NodeBed {
                id,
                eud: node.eud(),
                node_toml: node.node_toml().clone(),
            })
            .collect();
        Self {
            nodes,
            system,
            passphrase: Arc::new(passphrase),
            links: LinkPlan::new(run, image),
            events: run.events().clone(),
            flows: run.traffic().to_vec(),
            seed: run.seed(),
        }
    }

    /// The run's seed.
    #[must_use]
    pub(crate) const fn seed(&self) -> Seed {
        self.seed
    }

    /// The run's flows, which the run's traffic runs (ADR-110).
    #[must_use]
    pub(crate) fn flows(&self) -> &[Flow] {
        &self.flows
    }

    /// The run's events.
    #[must_use]
    pub(crate) const fn events(&self) -> &Timeline {
        &self.events
    }

    /// The run's radios as the link budget sees them, whose `card_max` the testbed reads.
    #[must_use]
    pub(crate) const fn links(&self) -> &LinkPlan {
        &self.links
    }

    /// The nodes, in ID order.
    #[must_use]
    pub fn nodes(&self) -> &[NodeBed] {
        &self.nodes
    }

    /// The nodes' containers, in ID order.
    pub fn containers(&self) -> impl Iterator<Item = NodeContainer<'_>> {
        self.nodes.iter().map(|node| self.container(node))
    }

    /// The container of `node`, one of the plan's nodes: its system, settings and passphrase.
    #[must_use]
    pub const fn container<'a>(&'a self, node: &'a NodeBed) -> NodeContainer<'a> {
        NodeContainer {
            node: node.id,
            system: &self.system,
            node_toml: &node.node_toml,
            passphrase: &self.passphrase,
        }
    }

    /// The same plan with `events`, which may name nodes it lacks: for the tests of a setup that
    /// cannot place a run's events.
    #[cfg(test)]
    pub(super) fn with_events(self, events: Timeline) -> Self {
        Self { events, ..self }
    }

    /// A plan of these nodes, for tests that need no scenario: each node's `node.toml` sets its ID,
    /// and the system and the passphrase are made up.
    #[cfg(test)]
    pub(super) fn of_nodes(nodes: impl IntoIterator<Item = (NodeId, Option<EudLink>)>) -> Self {
        let mut nodes: Vec<NodeBed> = nodes
            .into_iter()
            .map(|(id, eud)| NodeBed {
                id,
                eud: eud.map(|link| Eud {
                    link,
                    igmp: skein_sim_model::scenario::Igmp::Joins,
                }),
                node_toml: NodeToml::parse(format!("[node]\nid = {id}\n")).expect("node.toml"),
            })
            .collect();
        nodes.sort_by_key(|node| node.id);
        Self {
            nodes,
            system: NodeSystem::new("/nix/store/test-nixos-system-skein-sim".into())
                .expect("system"),
            passphrase: Arc::new(
                Passphrase::from_file_content(TEST_PASSPHRASE).expect("passphrase"),
            ),
            links: LinkPlan::none(),
            events: Timeline::default(),
            flows: Vec::new(),
            seed: Seed::from(0),
        }
    }

    /// The plan of `run` with the node image's configuration `image`, for tests: the system and
    /// the passphrase are made up.
    #[cfg(test)]
    pub(super) fn of_run(run: &Run, image: &ImageConfig) -> Self {
        Self::of(
            run,
            NodeSystem::new("/nix/store/test-nixos-system-skein-sim".into()).expect("system"),
            Passphrase::from_file_content(TEST_PASSPHRASE).expect("passphrase"),
            image,
        )
    }
}

/// The passphrase of [`Plan::of_nodes`].
#[cfg(test)]
pub(super) const TEST_PASSPHRASE: &[u8] = b"plan-of-nodes-passphrase";

/// A node's part of the testbed: its namespace with two radios and, if it has an EUD, the EUD's
/// namespace and the link between them; and its container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeBed {
    id: NodeId,
    /// Its EUD, if it has one: its link at the start, and whether it sends IGMP.
    eud: Option<Eud>,
    /// Its settings, which its container gets as `/persist/skein/node.toml`.
    node_toml: NodeToml,
}

impl NodeBed {
    /// The node.
    #[must_use]
    pub const fn id(&self) -> NodeId {
        self.id
    }

    /// The namespace the node's container runs in.
    #[must_use]
    pub(crate) const fn netns(&self) -> Netns {
        Netns::Node(self.id)
    }

    /// Its radios: `mesh24`, then `mesh5`.
    #[must_use]
    pub const fn radios(&self) -> [Radio; 2] {
        [
            Radio::new(self.id, Band::Mesh24),
            Radio::new(self.id, Band::Mesh5),
        ]
    }

    /// Its EUD link, if it has an EUD.
    #[must_use]
    pub const fn eud_link(&self) -> Option<EudVeth> {
        match self.eud {
            Some(eud) => Some(EudVeth {
                node: self.id,
                link: eud.link,
            }),
            None => None,
        }
    }

    /// Its EUD, if it has one.
    #[must_use]
    pub(crate) const fn eud(&self) -> Option<Eud> {
        self.eud
    }

    /// The namespaces it needs: its own, then its EUD's.
    pub fn namespaces(&self) -> impl Iterator<Item = Netns> + use<> {
        [Some(self.netns()), self.eud.map(|_| Netns::Eud(self.id))]
            .into_iter()
            .flatten()
    }
}

/// A node's container (ADR-090, ADR-098): `skein-<N>`, like its namespace. It boots the run's node
/// system in the node's namespace, with the node's `node.toml` and the run's passphrase in
/// `/persist/skein`.
#[derive(Debug, Clone, Copy)]
pub struct NodeContainer<'a> {
    node: NodeId,
    system: &'a NodeSystem,
    node_toml: &'a NodeToml,
    passphrase: &'a Arc<Passphrase>,
}

impl<'a> NodeContainer<'a> {
    /// The node.
    #[must_use]
    pub const fn node(&self) -> NodeId {
        self.node
    }

    /// The system it boots.
    #[must_use]
    pub const fn system(&self) -> &'a NodeSystem {
        self.system
    }

    /// Its `node.toml`.
    #[must_use]
    pub const fn node_toml(&self) -> &'a NodeToml {
        self.node_toml
    }

    /// The run's passphrase.
    #[must_use]
    pub fn passphrase(&self) -> &'a Passphrase {
        self.passphrase
    }

    /// The run's passphrase, shared, for a task that outlives this borrow of the plan: no copy of
    /// it is made.
    #[must_use]
    pub(crate) fn shared_passphrase(&self) -> Arc<Passphrase> {
        Arc::clone(self.passphrase)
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
    pub(crate) fn parse(name: &str) -> Option<Self> {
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
    pub(crate) const fn new(node: NodeId, band: Band) -> Self {
        Self { node, band }
    }

    /// The node.
    #[must_use]
    pub(crate) const fn node(self) -> NodeId {
        self.node
    }

    /// The band.
    #[must_use]
    pub(crate) const fn band(self) -> Band {
        self.band
    }

    /// Its permanent address: the band's 04 §9 MAC, `02:73:00:NN:00:24` or `02:73:00:NN:00:05`.
    #[must_use]
    pub(crate) const fn address(self) -> MacAddress {
        self.node.mac(MacRole::mesh(self.band))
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
    /// Node `node`'s EUD link, its EUD plugged in or not as `link` says.
    #[must_use]
    pub(crate) const fn new(node: NodeId, link: EudLink) -> Self {
        Self { node, link }
    }

    /// The node.
    #[must_use]
    pub(crate) const fn node(self) -> NodeId {
        self.node
    }

    /// The node's end, [`NODE_EUD_PORT`]: in the node's namespace, with the address of the EUD
    /// port's device side (04 §9), left down for the node to bring up.
    #[must_use]
    pub(crate) const fn node_end(self) -> VethEnd {
        VethEnd(End::Node(self.node))
    }

    /// The EUD's end, `EUD_INTERFACE`: in the EUD's namespace, with the address a node gives the
    /// EUD when it has no EEPROM to read one from, as the simulator has none (04 §9, ADR-070 D6),
    /// and the EUD's `eud_address`. It is up while the EUD is attached, so the node's port has a
    /// carrier exactly then.
    #[must_use]
    pub const fn eud_end(self) -> VethEnd {
        VethEnd(End::Eud(self))
    }
}

/// One end of a node's EUD link ([`EudVeth`]), as it is created: everything about it follows from
/// which end it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VethEnd(End);

/// Which end of an EUD link a [`VethEnd`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// The node's, [`EudVeth::node_end`].
    Node(NodeId),
    /// The EUD's, [`EudVeth::eud_end`].
    Eud(EudVeth),
}

impl VethEnd {
    /// The namespace it is created in.
    #[must_use]
    pub(crate) const fn netns(self) -> Netns {
        match self.0 {
            End::Node(node) => Netns::Node(node),
            End::Eud(link) => Netns::Eud(link.node),
        }
    }

    /// Its interface name.
    #[must_use]
    pub(crate) const fn name(self) -> IfName {
        match self.0 {
            End::Node(_) => NODE_EUD_PORT,
            End::Eud(_) => EUD_INTERFACE,
        }
    }

    /// Its address.
    #[must_use]
    pub(crate) const fn address(self) -> MacAddress {
        match self.0 {
            End::Node(node) => node.mac(MacRole::UsbDevice),
            End::Eud(link) => link.node.mac(MacRole::UsbHostFallback),
        }
    }

    /// Its IPv4 address in the mesh subnet, if it gets one when it is made: the EUD's end gets its
    /// `eud_address`, the node's none.
    #[must_use]
    pub(crate) const fn ip(self) -> Option<Ipv4Addr> {
        match self.0 {
            End::Node(_) => None,
            End::Eud(link) => Some(eud_address(link.node)),
        }
    }

    /// The length of the prefix of [`Self::ip`]: the mesh subnet's, `/16` (04 §9).
    #[expect(
        clippy::unused_self,
        reason = "read with the end's ip(); every end is in the mesh subnet (04 §9)"
    )]
    #[must_use]
    pub(crate) const fn prefix_length(self) -> u8 {
        MESH_SUBNET.prefix_length()
    }

    /// Whether it is brought up once made.
    #[must_use]
    pub const fn state(self) -> LinkState {
        match self.0 {
            End::Node(_) => LinkState::Down,
            End::Eud(link) => match link.link {
                EudLink::Attached => LinkState::Up,
                EudLink::Detached => LinkState::Down,
            },
        }
    }
}

/// Whether a veth end is brought up once made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    /// Brought up.
    Up,
    /// Left down: the node's own end, which the node brings up, or a detached EUD's.
    Down,
}

/// A network interface's name: what the kernel's `dev_valid_name` (`net/core/dev.c`) accepts, but
/// ASCII only: 1 to `IFNAMSIZ` − 1 printable ASCII bytes without `/` or `:`, and not `.` or `..`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IfName(&'static str);

impl IfName {
    /// The name `name`. In a constant, a name the kernel would refuse does not compile:
    ///
    /// ```compile_fail,E0080
    /// use skein_sim::testbed::IfName;
    /// const TOO_LONG: IfName = IfName::new("sixteen-bytes-xx");
    /// ```
    ///
    /// # Panics
    /// If `name` is not an interface name.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        assert!(
            is_interface_name(name.as_bytes()),
            "not an interface name (dev_valid_name)"
        );
        Self(name)
    }

    /// The name.
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for IfName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

/// Whether `name` is an [`IfName`].
const fn is_interface_name(name: &[u8]) -> bool {
    if name.is_empty() || name.len() >= IFNAMSIZ || matches!(name, [b'.'] | [b'.', b'.']) {
        return false;
    }
    let mut rest = name;
    while let [byte, tail @ ..] = rest {
        if !byte.is_ascii_graphic() || *byte == b'/' || *byte == b':' {
            return false;
        }
        rest = tail;
    }
    true
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
