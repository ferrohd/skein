// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The checks of a scenario's events: each read against the `[[nodes]]` (its targets and bands),
//! then the timeline, every event's targets able to take it at its time.

use std::collections::BTreeMap;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{Band, Mounting};

use super::state::{LinkState, Power, Uplink};
use super::{
    Action, EudChange, Event, EventKind, JamLength, LinkChange, OnBands, PowerChange, Timeline,
    UplinkChange,
};
use crate::ids::Link;
use crate::scenario::model::EudLink;
use crate::scenario::raw::events::{OnNode, RawEvent};
use crate::units::Seconds;

/// Events, each with an index of the caller's (its span), in time order and file order within a
/// time: what [`check_timeline`] reads, and turns into a [`Timeline`] only if every event passes.
#[derive(Debug)]
pub(crate) struct Sorted<I>(Vec<(I, Event)>);

impl<I> Sorted<I> {
    /// `events`, in file order, put in time order.
    pub(crate) fn new(mut events: Vec<(I, Event)>) -> Self {
        // A stable sort keeps the file's order among events at the same time.
        events.sort_by_key(|(_, event)| event.at);
        Self(events)
    }
}

#[cfg(test)]
impl Timeline {
    /// `events` in time order and their order within a time, unchecked: for tests.
    pub(crate) fn unchecked(events: impl IntoIterator<Item = Event>) -> Self {
        let Sorted(events) = Sorted::new(events.into_iter().map(|event| ((), event)).collect());
        Self(events.into_iter().map(|((), event)| event).collect())
    }
}

impl Event {
    /// The event of an `[[events]]` table. A link event's targets are read against `nodes`, the
    /// `[[nodes]]`, once: its two nodes are two of them, and its bands are the one it names, which
    /// both run, or without `band` the bands both run ([`OnBands`]). The timeline's check, the
    /// links' `Impairments` and the testbed take those bands as they are.
    pub(crate) fn read(
        raw: RawEvent,
        nodes: &BTreeMap<NodeId, Capabilities>,
    ) -> Result<Self, EventProblem> {
        fn on_node(e: OnNode, action: impl FnOnce(NodeId) -> Action) -> Event {
            Event {
                at: e.at_s.into(),
                action: action(e.node),
            }
        }
        let on_link = |at_s: Seconds, [a, b]: [NodeId; 2], band, change: LinkChange| {
            let link = Link::new(a, b).ok_or(EventProblem::LinkToItself(a))?;
            let bands = link_bands(link, band, change.kind().event(), nodes)?;
            Ok(Self {
                at: at_s.into(),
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
            RawEvent::LinkCut(e) => on_link(e.at_s, e.nodes, e.band, LinkChange::Cut)?,
            RawEvent::LinkRestore(e) => on_link(e.at_s, e.nodes, e.band, LinkChange::Restore)?,
            RawEvent::LinkDegrade(e) => on_link(
                e.at_s,
                e.nodes,
                e.band,
                LinkChange::Degrade(e.attenuation_db),
            )?,
            RawEvent::JamBand(e) => Self {
                at: e.at_s.into(),
                action: Action::Jam {
                    node: e.node,
                    band: e.band,
                    interference: e.interference_dbm,
                    length: e.duration_s.map_or(JamLength::UntilTheEnd, JamLength::For),
                },
            },
        })
    }
}

/// The bands `link`'s event `action` acts on: `band`, the one it names, which both nodes must run,
/// or without one the bands both run (ADR-107). Its nodes are checked lower ID first.
pub(super) fn link_bands(
    link: Link,
    band: Option<Band>,
    action: EventKind,
    nodes: &BTreeMap<NodeId, Capabilities>,
) -> Result<OnBands, EventProblem> {
    let mut mesh5 = true;
    for node in link.nodes() {
        let mounting = nodes
            .get(&node)
            .ok_or(EventProblem::NotANode(node))?
            .mounting;
        if let Some(band) = band {
            runs(mounting, band, action, node)?;
        }
        mesh5 = mesh5 && runs_mesh5(mounting);
    }
    Ok(match band {
        Some(band) => OnBands::One(band),
        None if mesh5 => OnBands::Both,
        None => OnBands::One(Band::Mesh24),
    })
}

/// Whether a node of `mounting` runs `mesh5`: only on the ground (05), so not without a mounting
/// (A1). Every node runs `mesh24`.
const fn runs_mesh5(mounting: Option<Mounting>) -> bool {
    match mounting {
        Some(Mounting::Ground) => true,
        Some(Mounting::Uas) | None => false,
    }
}

/// Whether a node of `mounting`, `node`, runs `band` for `action`.
const fn runs(
    mounting: Option<Mounting>,
    band: Band,
    action: EventKind,
    node: NodeId,
) -> Result<(), EventProblem> {
    match band {
        Band::Mesh24 => Ok(()),
        Band::Mesh5 if runs_mesh5(mounting) => Ok(()),
        Band::Mesh5 => Err(EventProblem::NoMesh5 { action, node }),
    }
}

/// What a node can do, from the scenario: the targets events and traffic may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Capabilities {
    /// Its uplink at the start: [`Uplink::Up`] for a gateway (`gateway.uplink_enabled`), `None`
    /// otherwise.
    pub(crate) uplink: Option<Uplink>,
    /// `node.mounting` in its settings: `mesh5` (radar, link events, jammers) needs `ground`.
    pub(crate) mounting: Option<Mounting>,
    /// Its EUD's link at the start, if it has one.
    pub(crate) eud: Option<EudLink>,
}

/// Why an event cannot happen where and when the scenario puts it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum EventProblem {
    /// At or after the end of the run: it never happens.
    #[error("at {} s, not before the end of the run ({} s)", at.as_secs_f64(), end.as_secs_f64())]
    AfterTheEnd {
        /// When.
        at: Duration,
        /// The run's duration.
        end: Duration,
    },
    /// The node is not one of the `[[nodes]]`.
    #[error(
        "node {0} is not one of the [[nodes]]: a group's member is {{ group, member }} or \
         {{ group, drawn }}"
    )]
    NotANode(NodeId),
    /// A link from a node to itself.
    #[error("a link joins two different nodes, not node {0} to itself")]
    LinkToItself(NodeId),
    /// The node's power does not allow it.
    #[error("{action}: node {node} is {state}")]
    Power {
        /// The event.
        action: EventKind,
        /// The node.
        node: NodeId,
        /// Its power then.
        state: Power,
    },
    /// Radar, or a link event or jammer on `mesh5`, at a node without `mesh5`.
    #[error("{action}: node {node} runs no mesh5; its settings need node.mounting = \"ground\"")]
    NoMesh5 {
        /// The event.
        action: EventKind,
        /// The node.
        node: NodeId,
    },
    /// An uplink event on a node that is not a gateway.
    #[error(
        "{action}: node {node} is not a gateway; its settings need gateway.uplink_enabled = true"
    )]
    NotAGateway {
        /// The event.
        action: EventKind,
        /// The node.
        node: NodeId,
    },
    /// The uplink's state does not allow it.
    #[error("{action}: the uplink of node {node} is {state}")]
    Uplink {
        /// The event.
        action: EventKind,
        /// The gateway.
        node: NodeId,
        /// Its uplink then.
        state: Uplink,
    },
    /// An EUD event on a node without an EUD.
    #[error("{action}: node {node} has no eud")]
    NoEud {
        /// The event.
        action: EventKind,
        /// The node.
        node: NodeId,
    },
    /// The EUD's link does not allow it.
    #[error("{action}: the EUD of node {node} is {state}")]
    Eud {
        /// The event.
        action: EventKind,
        /// The node.
        node: NodeId,
        /// Its link then.
        state: EudLink,
    },
    /// The link's state on a band does not allow it.
    #[error("{action}: link {link} is {state} on {band}")]
    Link {
        /// The event.
        action: EventKind,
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
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::AfterTheEnd { .. } => "event-after-the-end",
            Self::NotANode(_) => "not-a-node",
            Self::LinkToItself(_) => "link-to-itself",
            Self::Power { .. } => "power-state",
            Self::NoMesh5 { .. } => "no-mesh5",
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
    /// Its mounting, which does not change.
    mounting: Option<Mounting>,
}

/// Checks a timeline: every event's targets exist and can take it at its time. Only this makes a
/// [`Timeline`] with events, so a run's events have always passed it.
///
/// # Errors
/// Every problem, each with its event's index, in the timeline's order.
pub(crate) fn check_timeline<I>(
    events: Sorted<I>,
    end: Duration,
    nodes: &BTreeMap<NodeId, Capabilities>,
) -> Result<Timeline, NonEmpty<(I, EventProblem)>> {
    let mut world = World {
        nodes: nodes
            .iter()
            .map(|(&id, c)| {
                let state = NodeState {
                    power: Power::Running,
                    uplink: c.uplink,
                    eud: c.eud,
                    mounting: c.mounting,
                };
                (id, state)
            })
            .collect(),
        links: BTreeMap::new(),
        jams: BTreeMap::new(),
    };
    let Sorted(events) = events;
    let mut timeline = Vec::with_capacity(events.len());
    let mut problems = Vec::new();
    for (index, event) in events {
        if event.at >= end {
            problems.push((index, EventProblem::AfterTheEnd { at: event.at, end }));
            continue;
        }
        match world.apply(event) {
            Ok(()) => timeline.push(event),
            Err(problem) => problems.push((index, problem)),
        }
    }
    NonEmpty::try_from_vec(problems).map_or(Ok(Timeline(timeline)), Err)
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
                n.runs(Band::Mesh5, action, node)?;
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
                let next = state.after(change).ok_or(EventProblem::Eud {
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
                // Its nodes and bands were read against the [[nodes]] (`Event::read`). Every band
                // first, so a refused event changes none.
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
                node, band, length, ..
            } => {
                self.node(node)?.runs(band, action, node)?;
                let jammed = self
                    .jams
                    .get(&(node, band))
                    .is_some_and(|until| until.is_none_or(|until| until > event.at));
                if jammed {
                    return Err(EventProblem::JamOverlap { node, band });
                }
                self.jams.insert((node, band), length.end(event.at));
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

impl NodeState {
    /// Whether the node, `node`, can run `band` for `action`: `mesh5` only on the ground (05).
    const fn runs(&self, band: Band, action: EventKind, node: NodeId) -> Result<(), EventProblem> {
        runs(self.mounting, band, action, node)
    }
}
