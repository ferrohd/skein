// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Events (08 §2.4, ADR-092): what happens to nodes, links and bands during a run, and the checks
//! that make a timeline possible: a node goes down only while it runs, an uplink comes back only
//! after it went, a link is restored only after it was cut or degraded.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use skein_common::config::NodeId;
use skein_common::regulatory::Band;
use strum::VariantArray;

use super::model::EudLink;
use super::values::{PositiveSeconds, Seconds};

/// Something that happens at a time of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    /// When, from the start of the run.
    pub at: Duration,
    /// What.
    pub action: Action,
}

/// What an event does. Strengths (how much a link degrades, how loud a jammer is) arrive with
/// S2.09.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// A node's power: `node_down`, `node_up`, `crash`, `reboot`.
    Power {
        /// The node.
        node: NodeId,
        /// The change.
        change: PowerChange,
    },
    /// A radar pulse on the node's current `mesh5` pair (`radar`); the whole mesh moves on (04 §4.4).
    Radar {
        /// The node that detects it.
        node: NodeId,
    },
    /// A gateway's WAN: `uplink_down`, `uplink_up`, `uplink_unreachable`.
    Uplink {
        /// The gateway.
        node: NodeId,
        /// The change.
        change: UplinkChange,
    },
    /// A node's end-user device: `eud_attach`, `eud_detach`.
    Eud {
        /// The node.
        node: NodeId,
        /// The change.
        change: EudChange,
    },
    /// A link between two nodes, both directions: `link_cut`, `link_restore`, `link_degrade`.
    Link {
        /// The two nodes.
        link: Link,
        /// The bands it acts on.
        bands: OnBands,
        /// The change.
        change: LinkChange,
    },
    /// A jammer near a node's receiver on one band (`jam_band`).
    Jam {
        /// The node whose receiver is jammed.
        node: NodeId,
        /// The band.
        band: Band,
        /// How long; `None`: until the run ends.
        duration: Option<Duration>,
    },
}

impl Action {
    /// The event kind's name in a scenario file.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Power { change, .. } => match change {
                PowerChange::Down => "node_down",
                PowerChange::Up => "node_up",
                PowerChange::Crash => "crash",
                PowerChange::Reboot => "reboot",
            },
            Self::Radar { .. } => "radar",
            Self::Uplink { change, .. } => match change {
                UplinkChange::Down => "uplink_down",
                UplinkChange::Up => "uplink_up",
                UplinkChange::Unreachable => "uplink_unreachable",
            },
            Self::Eud { change, .. } => match change {
                EudChange::Attach => "eud_attach",
                EudChange::Detach => "eud_detach",
            },
            Self::Link { change, .. } => match change {
                LinkChange::Cut => "link_cut",
                LinkChange::Restore => "link_restore",
                LinkChange::Degrade => "link_degrade",
            },
            Self::Jam { .. } => "jam_band",
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::Power { node, .. }
            | Self::Radar { node }
            | Self::Uplink { node, .. }
            | Self::Eud { node, .. } => write!(f, "{kind} on node {node}"),
            Self::Link { link, bands, .. } => write!(f, "{kind} {link} on {bands}"),
            Self::Jam {
                node,
                band,
                duration,
            } => {
                write!(f, "{kind} on node {node}, {band}")?;
                match duration {
                    Some(d) => write!(f, ", for {} s", d.as_secs_f64()),
                    None => f.write_str(", until the end"),
                }
            }
        }
    }
}

impl fmt::Display for Event {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} s: {}", self.at.as_secs_f64(), self.action)
    }
}

/// Two different nodes, in ID order: a link is the same from either end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Link {
    low: NodeId,
    high: NodeId,
}

impl Link {
    /// The link between `a` and `b`; `None` if they are the same node.
    #[must_use]
    pub fn new(a: NodeId, b: NodeId) -> Option<Self> {
        match a.cmp(&b) {
            std::cmp::Ordering::Less => Some(Self { low: a, high: b }),
            std::cmp::Ordering::Greater => Some(Self { low: b, high: a }),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// Its two nodes, lower ID first.
    #[must_use]
    pub const fn nodes(self) -> [NodeId; 2] {
        [self.low, self.high]
    }
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}–{}", self.low, self.high)
    }
}

/// The bands a link event acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnBands {
    /// Both bands: the default, a link dead or degraded as a whole (T3, T12).
    Both,
    /// One band.
    One(Band),
}

impl OnBands {
    /// The bands.
    pub fn bands(self) -> impl Iterator<Item = Band> {
        Band::VARIANTS
            .iter()
            .copied()
            .filter(move |&b| matches!(self, Self::Both) || self == Self::One(b))
    }
}

impl fmt::Display for OnBands {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Both => f.write_str("both bands"),
            Self::One(band) => write!(f, "{band}"),
        }
    }
}

/// A change of a node's power.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerChange {
    /// Shut down cleanly.
    Down,
    /// Started.
    Up,
    /// Stopped without shutting down.
    Crash,
    /// Restarted.
    Reboot,
}

/// A node's power during a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    /// Running.
    Running,
    /// Shut down.
    Down,
    /// Crashed.
    Crashed,
}

impl fmt::Display for Power {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Running => "running",
            Self::Down => "down",
            Self::Crashed => "crashed",
        })
    }
}

impl Power {
    /// The state after `change`; `None` when the change cannot happen in this state.
    #[must_use]
    pub const fn after(self, change: PowerChange) -> Option<Self> {
        match (self, change) {
            (Self::Running, PowerChange::Down) => Some(Self::Down),
            (Self::Running, PowerChange::Crash) => Some(Self::Crashed),
            (Self::Running, PowerChange::Reboot)
            | (Self::Down | Self::Crashed, PowerChange::Up) => Some(Self::Running),
            (Self::Running, PowerChange::Up)
            | (
                Self::Down | Self::Crashed,
                PowerChange::Down | PowerChange::Crash | PowerChange::Reboot,
            ) => None,
        }
    }
}

/// A change of a gateway's WAN.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UplinkChange {
    /// Carrier lost (the cable pulled).
    Down,
    /// Back: carrier and the ping targets.
    Up,
    /// Carrier and DHCP lease kept, ping targets failing (07 §7.6).
    Unreachable,
}

/// A gateway's WAN during a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uplink {
    /// Working.
    Up,
    /// No carrier.
    Down,
    /// Carrier, but the ping targets fail.
    Unreachable,
}

impl fmt::Display for Uplink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Unreachable => "unreachable",
        })
    }
}

impl Uplink {
    /// The state after `change`; `None` when the change cannot happen in this state.
    #[must_use]
    pub const fn after(self, change: UplinkChange) -> Option<Self> {
        match (self, change) {
            (Self::Up | Self::Unreachable, UplinkChange::Down) => Some(Self::Down),
            (Self::Up, UplinkChange::Unreachable) => Some(Self::Unreachable),
            (Self::Down | Self::Unreachable, UplinkChange::Up) => Some(Self::Up),
            (Self::Up, UplinkChange::Up)
            | (Self::Down, UplinkChange::Down | UplinkChange::Unreachable)
            | (Self::Unreachable, UplinkChange::Unreachable) => None,
        }
    }
}

/// A change of an EUD's link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EudChange {
    /// Plugged in.
    Attach,
    /// Unplugged.
    Detach,
}

/// The state of an EUD's link after `change`; `None` when the change cannot happen in `link`.
#[must_use]
pub(crate) const fn eud_after(link: EudLink, change: EudChange) -> Option<EudLink> {
    match (link, change) {
        (EudLink::Detached, EudChange::Attach) => Some(EudLink::Attached),
        (EudLink::Attached, EudChange::Detach) => Some(EudLink::Detached),
        (EudLink::Attached, EudChange::Attach) | (EudLink::Detached, EudChange::Detach) => None,
    }
}

/// A change of a link on a band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkChange {
    /// Cut: the stations lose each other.
    Cut,
    /// Back to what propagation gives.
    Restore,
    /// Weaker, the stations still alive (08 §2.4); by how much: S2.09.
    Degrade,
}

/// A link on a band during a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    /// As propagation gives it.
    Normal,
    /// Cut.
    Cut,
    /// Degraded.
    Degraded,
}

impl fmt::Display for LinkState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Normal => "neither cut nor degraded",
            Self::Cut => "cut",
            Self::Degraded => "degraded",
        })
    }
}

impl LinkState {
    /// The state after `change`; `None` when the change cannot happen in this state.
    #[must_use]
    pub const fn after(self, change: LinkChange) -> Option<Self> {
        match (self, change) {
            (Self::Normal | Self::Degraded, LinkChange::Cut) => Some(Self::Cut),
            (Self::Normal | Self::Degraded, LinkChange::Degrade) => Some(Self::Degraded),
            (Self::Cut | Self::Degraded, LinkChange::Restore) => Some(Self::Normal),
            (Self::Cut, LinkChange::Cut | LinkChange::Degrade)
            | (Self::Normal, LinkChange::Restore) => None,
        }
    }
}

/// A band by its name in a scenario file.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(try_from = "String")]
pub(super) struct BandName(pub(super) Band);

impl TryFrom<String> for BandName {
    type Error = skein_common::name::UnknownName;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        name.parse().map(Self)
    }
}

/// An `[[events]]` table as serde reads it: the kind, then the fields of that kind.
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum RawEvent {
    NodeDown(OnNode),
    NodeUp(OnNode),
    Crash(OnNode),
    Reboot(OnNode),
    Radar(OnNode),
    UplinkDown(OnNode),
    UplinkUp(OnNode),
    UplinkUnreachable(OnNode),
    EudAttach(OnNode),
    EudDetach(OnNode),
    LinkCut(OnLink),
    LinkRestore(OnLink),
    LinkDegrade(OnLink),
    JamBand(OnBand),
}

/// An event on one node.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OnNode {
    at_s: Seconds,
    node: NodeId,
}

/// An event on a link.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OnLink {
    at_s: Seconds,
    nodes: [NodeId; 2],
    band: Option<BandName>,
}

/// A jammer near a node on a band.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OnBand {
    at_s: Seconds,
    node: NodeId,
    band: BandName,
    duration_s: Option<PositiveSeconds>,
}

/// An event's raw link names one node twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SameNodeTwice(pub(super) NodeId);

impl TryFrom<RawEvent> for Event {
    type Error = SameNodeTwice;

    fn try_from(raw: RawEvent) -> Result<Self, Self::Error> {
        fn on_node(e: OnNode, action: impl FnOnce(NodeId) -> Action) -> Event {
            Event {
                at: e.at_s.into(),
                action: action(e.node),
            }
        }
        let on_link = |e: OnLink, change| {
            let [a, b] = e.nodes;
            let link = Link::new(a, b).ok_or(SameNodeTwice(a))?;
            let bands = e.band.map_or(OnBands::Both, |b| OnBands::One(b.0));
            Ok(Self {
                at: e.at_s.into(),
                action: Action::Link {
                    link,
                    bands,
                    change,
                },
            })
        };
        let power = |change| move |node| Action::Power { node, change };
        Ok(match raw {
            RawEvent::NodeDown(e) => on_node(e, power(PowerChange::Down)),
            RawEvent::NodeUp(e) => on_node(e, power(PowerChange::Up)),
            RawEvent::Crash(e) => on_node(e, power(PowerChange::Crash)),
            RawEvent::Reboot(e) => on_node(e, power(PowerChange::Reboot)),
            RawEvent::Radar(e) => on_node(e, |node| Action::Radar { node }),
            RawEvent::UplinkDown(e) => on_node(e, |node| Action::Uplink {
                node,
                change: UplinkChange::Down,
            }),
            RawEvent::UplinkUp(e) => on_node(e, |node| Action::Uplink {
                node,
                change: UplinkChange::Up,
            }),
            RawEvent::UplinkUnreachable(e) => on_node(e, |node| Action::Uplink {
                node,
                change: UplinkChange::Unreachable,
            }),
            RawEvent::EudAttach(e) => on_node(e, |node| Action::Eud {
                node,
                change: EudChange::Attach,
            }),
            RawEvent::EudDetach(e) => on_node(e, |node| Action::Eud {
                node,
                change: EudChange::Detach,
            }),
            RawEvent::LinkCut(e) => on_link(e, LinkChange::Cut)?,
            RawEvent::LinkRestore(e) => on_link(e, LinkChange::Restore)?,
            RawEvent::LinkDegrade(e) => on_link(e, LinkChange::Degrade)?,
            RawEvent::JamBand(e) => Self {
                at: e.at_s.into(),
                action: Action::Jam {
                    node: e.node,
                    band: e.band.0,
                    duration: e.duration_s.map(Into::into),
                },
            },
        })
    }
}

/// What a node can do, from the scenario: the targets events and traffic may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Capabilities {
    /// `gateway.uplink_enabled` in its settings.
    pub(super) gateway: bool,
    /// `node.mounting = "ground"` in its settings: it runs `mesh5`.
    pub(super) ground: bool,
    /// Its EUD's link at the start, if it has one.
    pub(super) eud: Option<EudLink>,
}

/// Why an event cannot happen where and when the scenario puts it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EventProblem {
    /// At or after the end of the run: it never happens.
    #[error("at {} s, not before the end of the run ({} s)", at.as_secs_f64(), end.as_secs_f64())]
    AfterTheEnd {
        /// When.
        at: Duration,
        /// The run's duration.
        end: Duration,
    },
    /// The node is not one of the `[[nodes]]`.
    #[error("node {0} is not one of the [[nodes]]: events and traffic name nodes with a fixed ID")]
    NotANode(NodeId),
    /// A link from a node to itself.
    #[error("a link joins two different nodes, not node {0} to itself")]
    LinkToItself(NodeId),
    /// The node's power does not allow it.
    #[error("{action}: node {node} is {state}")]
    Power {
        /// The event.
        action: &'static str,
        /// The node.
        node: NodeId,
        /// Its power then.
        state: Power,
    },
    /// Radar on a node without `mesh5`.
    #[error("radar: node {0} runs no mesh5; its settings need node.mounting = \"ground\"")]
    NoMesh5(NodeId),
    /// An uplink event on a node that is not a gateway.
    #[error(
        "{action}: node {node} is not a gateway; its settings need gateway.uplink_enabled = true"
    )]
    NotAGateway {
        /// The event.
        action: &'static str,
        /// The node.
        node: NodeId,
    },
    /// The uplink's state does not allow it.
    #[error("{action}: the uplink of node {node} is {state}")]
    Uplink {
        /// The event.
        action: &'static str,
        /// The gateway.
        node: NodeId,
        /// Its uplink then.
        state: Uplink,
    },
    /// An EUD event on a node without an EUD.
    #[error("{action}: node {node} has no eud")]
    NoEud {
        /// The event.
        action: &'static str,
        /// The node.
        node: NodeId,
    },
    /// The EUD's link does not allow it.
    #[error("{action}: the EUD of node {node} is {state}")]
    Eud {
        /// The event.
        action: &'static str,
        /// The node.
        node: NodeId,
        /// Its link then.
        state: EudLink,
    },
    /// The link's state on a band does not allow it.
    #[error("{action}: link {link} is {state} on {band}")]
    Link {
        /// The event.
        action: &'static str,
        /// The link.
        link: Link,
        /// The band.
        band: Band,
        /// Its state then.
        state: LinkState,
    },
    /// A jammer on a node and band already jammed.
    #[error("jam_band: node {node} is already jammed on {band} then")]
    JamOverlap {
        /// The node.
        node: NodeId,
        /// The band.
        band: Band,
    },
}

impl EventProblem {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::AfterTheEnd { .. } => "event-after-the-end",
            Self::NotANode(_) => "not-a-node",
            Self::LinkToItself(_) => "link-to-itself",
            Self::Power { .. } => "power-state",
            Self::NoMesh5(_) => "no-mesh5",
            Self::NotAGateway { .. } => "not-a-gateway",
            Self::Uplink { .. } => "uplink-state",
            Self::NoEud { .. } => "no-eud",
            Self::Eud { .. } => "eud-state",
            Self::Link { .. } => "link-state",
            Self::JamOverlap { .. } => "jam-overlap",
        }
    }
}

/// The state of every `[[nodes]]` entry, link and jammer along a timeline.
#[derive(Debug)]
struct World {
    nodes: BTreeMap<NodeId, NodeState>,
    links: BTreeMap<(Link, Band), LinkState>,
    /// Until when each node and band is jammed; `None`: until the end.
    jams: BTreeMap<(NodeId, Band), Option<Duration>>,
}

/// A node's state along a timeline.
#[derive(Debug)]
struct NodeState {
    power: Power,
    /// `None`: not a gateway.
    uplink: Option<Uplink>,
    /// `None`: no EUD.
    eud: Option<EudLink>,
    /// Whether it runs `mesh5`.
    ground: bool,
}

/// Checks a timeline: every event's targets exist and can take it at its time. `events` are in
/// time order, file order within a time; each comes with an index of the caller's (its span).
/// Returns each problem with its event's index.
pub(super) fn check_timeline<I: Clone>(
    events: &[(I, Event)],
    end: Duration,
    nodes: &BTreeMap<NodeId, Capabilities>,
) -> Vec<(I, EventProblem)> {
    let mut world = World {
        nodes: nodes
            .iter()
            .map(|(&id, c)| {
                let state = NodeState {
                    power: Power::Running,
                    uplink: c.gateway.then_some(Uplink::Up),
                    eud: c.eud,
                    ground: c.ground,
                };
                (id, state)
            })
            .collect(),
        links: BTreeMap::new(),
        jams: BTreeMap::new(),
    };
    let mut problems = Vec::new();
    for (index, event) in events {
        if event.at >= end {
            problems.push((
                index.clone(),
                EventProblem::AfterTheEnd { at: event.at, end },
            ));
            continue;
        }
        if let Err(problem) = world.apply(*event) {
            problems.push((index.clone(), problem));
        }
    }
    problems
}

impl World {
    /// Applies `event`, or says why it cannot happen; a refused event changes nothing.
    fn apply(&mut self, event: Event) -> Result<(), EventProblem> {
        let action = event.action.kind();
        match event.action {
            Action::Power { node, change } => {
                let n = self.node(node)?;
                let state = n.power;
                n.power = state.after(change).ok_or(EventProblem::Power {
                    action,
                    node,
                    state,
                })?;
            }
            Action::Radar { node } => {
                let n = self.node(node)?;
                if !n.ground {
                    return Err(EventProblem::NoMesh5(node));
                }
                if n.power != Power::Running {
                    return Err(EventProblem::Power {
                        action,
                        node,
                        state: n.power,
                    });
                }
            }
            Action::Uplink { node, change } => {
                let n = self.node(node)?;
                let state = n.uplink.ok_or(EventProblem::NotAGateway { action, node })?;
                let next = state.after(change).ok_or(EventProblem::Uplink {
                    action,
                    node,
                    state,
                })?;
                n.uplink = Some(next);
            }
            Action::Eud { node, change } => {
                let n = self.node(node)?;
                let state = n.eud.ok_or(EventProblem::NoEud { action, node })?;
                let next = eud_after(state, change).ok_or(EventProblem::Eud {
                    action,
                    node,
                    state,
                })?;
                n.eud = Some(next);
            }
            Action::Link {
                link,
                bands,
                change,
            } => {
                for node in link.nodes() {
                    self.node(node)?;
                }
                // Every band first, so a refused event changes none.
                let mut next = Vec::new();
                for band in bands.bands() {
                    let state = self
                        .links
                        .get(&(link, band))
                        .copied()
                        .unwrap_or(LinkState::Normal);
                    let after = state.after(change).ok_or(EventProblem::Link {
                        action,
                        link,
                        band,
                        state,
                    })?;
                    next.push(((link, band), after));
                }
                self.links.extend(next);
            }
            Action::Jam {
                node,
                band,
                duration,
            } => {
                self.node(node)?;
                let jammed = self
                    .jams
                    .get(&(node, band))
                    .is_some_and(|until| until.is_none_or(|until| until > event.at));
                if jammed {
                    return Err(EventProblem::JamOverlap { node, band });
                }
                let until = duration.map(|d| event.at.saturating_add(d));
                self.jams.insert((node, band), until);
            }
        }
        Ok(())
    }

    /// A `[[nodes]]` entry's state.
    fn node(&mut self, node: NodeId) -> Result<&mut NodeState, EventProblem> {
        self.nodes
            .get_mut(&node)
            .ok_or(EventProblem::NotANode(node))
    }
}

#[cfg(test)]
mod tests;
