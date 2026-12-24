// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Events (08 §2.4, ADR-092, ADR-107): what happens to nodes, links and bands during a run, and
//! the checks that make a timeline possible: a node goes down only while it runs, an uplink comes
//! back only after it went, a link is restored only after it was cut or degraded.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Deref;
use std::time::Duration;

use serde::Deserialize;
use skein_common::config::NodeId;
use skein_common::name::{TextForm, UnknownName};
use skein_common::regulatory::{Band, Mounting};
use skein_common::units::Dbm;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use super::model::EudLink;
use super::values::{Attenuation, PositiveSeconds, Seconds};

/// An event kind. The text form is its name in a scenario file (`kind = "…"`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(crate) enum EventKind {
    /// [`PowerChange::Down`].
    #[strum(to_string = "node_down")]
    NodeDown,
    /// [`PowerChange::Up`].
    #[strum(to_string = "node_up")]
    NodeUp,
    /// [`PowerChange::Crash`].
    #[strum(to_string = "crash")]
    Crash,
    /// [`PowerChange::Reboot`].
    #[strum(to_string = "reboot")]
    Reboot,
    /// [`Action::Radar`].
    #[strum(to_string = "radar")]
    Radar,
    /// [`UplinkChange::Down`].
    #[strum(to_string = "uplink_down")]
    UplinkDown,
    /// [`UplinkChange::Up`].
    #[strum(to_string = "uplink_up")]
    UplinkUp,
    /// [`UplinkChange::Unreachable`].
    #[strum(to_string = "uplink_unreachable")]
    UplinkUnreachable,
    /// [`EudChange::Attach`].
    #[strum(to_string = "eud_attach")]
    EudAttach,
    /// [`EudChange::Detach`].
    #[strum(to_string = "eud_detach")]
    EudDetach,
    /// [`LinkChange::Cut`].
    #[strum(to_string = "link_cut")]
    LinkCut,
    /// [`LinkChange::Restore`].
    #[strum(to_string = "link_restore")]
    LinkRestore,
    /// [`LinkChange::Degrade`].
    #[strum(to_string = "link_degrade")]
    LinkDegrade,
    /// [`Action::Jam`].
    #[strum(to_string = "jam_band")]
    JamBand,
}

impl TextForm for EventKind {
    const WHAT: &'static str = "event kind";
}

/// Something that happens at a time of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    /// When, from the start of the run.
    pub(crate) at: Duration,
    /// What.
    pub(crate) action: Action,
}

/// What an event does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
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
    /// A jammer near a node's receiver on one band (`jam_band`): every link into the node on the
    /// band, and only those, lose what the jammer adds to the noise (ADR-107).
    Jam {
        /// The node whose receiver is jammed.
        node: NodeId,
        /// The band.
        band: Band,
        /// The jammer's power at the node's receiver over 20 MHz, the bandwidth of the SNR
        /// (ADR-087): `interference_dbm`.
        interference: Dbm,
        /// How long.
        length: JamLength,
    },
}

/// How long a jammer lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JamLength {
    /// This long, more than no time.
    For(PositiveSeconds),
    /// Until the run ends.
    UntilTheEnd,
}

impl JamLength {
    /// The end of a jammer that starts at `start`; `None`: the end of the run.
    #[must_use]
    pub(crate) const fn end(self, start: Duration) -> Option<Duration> {
        match self {
            Self::For(length) => Some(start.saturating_add(length.get())),
            Self::UntilTheEnd => None,
        }
    }
}

impl Action {
    /// The event's kind.
    #[must_use]
    pub(crate) const fn kind(&self) -> EventKind {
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
            Self::Link { change, .. } => change.kind(),
            Self::Jam { .. } => EventKind::JamBand,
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
            Self::Link {
                link,
                bands,
                change,
            } => {
                write!(f, "{kind} {link} on {bands}")?;
                match change {
                    LinkChange::Degrade(attenuation) => write!(f, " by {attenuation}"),
                    LinkChange::Cut | LinkChange::Restore => Ok(()),
                }
            }
            Self::Jam {
                node,
                band,
                interference,
                length,
            } => {
                write!(f, "{kind} on node {node}, {band}, at {interference}")?;
                match length {
                    JamLength::For(d) => write!(f, ", for {} s", d.get().as_secs_f64()),
                    JamLength::UntilTheEnd => f.write_str(", until the end"),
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

/// A run's events in time order, file order within a time: sorted when made, from the checked
/// list of the scenario's events.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Timeline(Vec<Event>);

impl Deref for Timeline {
    type Target = [Event];

    fn deref(&self) -> &[Event] {
        &self.0
    }
}

#[cfg(test)]
impl Timeline {
    /// `events` in time order and their order within a time, unchecked: for tests.
    pub(crate) fn unchecked(events: impl IntoIterator<Item = Event>) -> Self {
        Sorted::new(events.into_iter().map(|event| ((), event)).collect()).into()
    }
}

impl<'a> IntoIterator for &'a Timeline {
    type Item = &'a Event;
    type IntoIter = std::slice::Iter<'a, Event>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// Events, each with an index of the caller's (its span), in time order and file order within a
/// time: what [`check_timeline`] reads.
#[derive(Debug)]
pub(super) struct Sorted<I>(Vec<(I, Event)>);

impl<I> Sorted<I> {
    /// `events`, in file order, put in time order.
    pub(super) fn new(mut events: Vec<(I, Event)>) -> Self {
        // A stable sort keeps the file's order among events at the same time.
        events.sort_by_key(|(_, event)| event.at);
        Self(events)
    }
}

impl<I> From<Sorted<I>> for Timeline {
    fn from(Sorted(events): Sorted<I>) -> Self {
        Self(events.into_iter().map(|(_, event)| event).collect())
    }
}

/// Two different nodes, in ID order: a link is the same from either end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Link {
    low: NodeId,
    high: NodeId,
}

impl Link {
    /// The link between `a` and `b`; `None` if they are the same node.
    #[must_use]
    pub(crate) fn new(a: NodeId, b: NodeId) -> Option<Self> {
        match a.cmp(&b) {
            std::cmp::Ordering::Less => Some(Self { low: a, high: b }),
            std::cmp::Ordering::Greater => Some(Self { low: b, high: a }),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// Its two nodes, lower ID first.
    #[must_use]
    pub(crate) const fn nodes(self) -> [NodeId; 2] {
        [self.low, self.high]
    }
}

impl fmt::Display for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}–{}", self.low, self.high)
    }
}

/// The bands a link event acts on, as the scenario's check reads them: the band it names, or
/// without `band` the bands both its nodes run (ADR-107), `mesh5` only between `ground` nodes (05).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnBands {
    /// Both bands: an event without `band` between two nodes that run both, a link dead or
    /// degraded as a whole (T3, T12).
    Both,
    /// One band: the one the event names, or `mesh24` for an event without `band` at a node that
    /// runs no `mesh5`.
    One(Band),
}

impl OnBands {
    /// The bands.
    pub(crate) fn bands(self) -> impl Iterator<Item = Band> {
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
pub(crate) enum PowerChange {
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
pub(crate) enum Power {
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
    pub(crate) const fn after(self, change: PowerChange) -> Option<Self> {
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
pub(crate) enum UplinkChange {
    /// Carrier lost (the cable pulled).
    Down,
    /// Back: carrier and the ping targets.
    Up,
    /// Carrier and DHCP lease kept, ping targets failing (07 §7.6).
    Unreachable,
}

/// A gateway's WAN during a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Uplink {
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
    pub(crate) const fn after(self, change: UplinkChange) -> Option<Self> {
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
pub(crate) enum EudChange {
    /// Plugged in.
    Attach,
    /// Unplugged.
    Detach,
}

impl EudLink {
    /// The state after `change`; `None` when the change cannot happen in this state.
    #[must_use]
    pub(crate) const fn after(self, change: EudChange) -> Option<Self> {
        match (self, change) {
            (Self::Detached, EudChange::Attach) => Some(Self::Attached),
            (Self::Attached, EudChange::Detach) => Some(Self::Detached),
            (Self::Attached, EudChange::Attach) | (Self::Detached, EudChange::Detach) => None,
        }
    }
}

/// A change of a link on a band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkChange {
    /// Cut: the stations lose each other.
    Cut,
    /// Back to what propagation gives.
    Restore,
    /// Weaker, the stations still alive (08 §2.4): this much more loss on the path, in both
    /// directions, while the link still follows the nodes (`attenuation_db`, ADR-107). A link
    /// already degraded takes the new attenuation in place of the old.
    Degrade(Attenuation),
}

impl LinkChange {
    /// The event's kind.
    const fn kind(self) -> EventKind {
        match self {
            Self::Cut => EventKind::LinkCut,
            Self::Restore => EventKind::LinkRestore,
            Self::Degrade(_) => EventKind::LinkDegrade,
        }
    }
}

/// A link on a band during a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkState {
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
    pub(crate) const fn after(self, change: LinkChange) -> Option<Self> {
        match (self, change) {
            (Self::Normal | Self::Degraded, LinkChange::Cut) => Some(Self::Cut),
            (Self::Normal | Self::Degraded, LinkChange::Degrade(_)) => Some(Self::Degraded),
            (Self::Cut | Self::Degraded, LinkChange::Restore) => Some(Self::Normal),
            (Self::Cut, LinkChange::Cut | LinkChange::Degrade(_))
            | (Self::Normal, LinkChange::Restore) => None,
        }
    }
}

/// An `[[events]]` table as serde reads it: the kind, then the fields of that kind. The names are
/// [`EventKind`]'s text forms (a test reads every kind).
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
    LinkDegrade(OnDegrade),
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
    band: Option<Band>,
}

/// A link's degradation: an event on a link, with its strength.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OnDegrade {
    at_s: Seconds,
    nodes: [NodeId; 2],
    band: Option<Band>,
    attenuation_db: Attenuation,
}

/// A jammer near a node on a band.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OnBand {
    at_s: Seconds,
    node: NodeId,
    band: Band,
    interference_dbm: Dbm,
    duration_s: Option<PositiveSeconds>,
}

impl Event {
    /// The event of an `[[events]]` table. A link event's targets are read against `nodes`, the
    /// `[[nodes]]`, once: its two nodes are two of them, and its bands are the one it names, which
    /// both run, or without `band` the bands both run ([`OnBands`]). The timeline's check, the
    /// links' `Impairments` and the testbed take those bands as they are.
    pub(super) fn read(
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
            let bands = link_bands(link, band, change.kind(), nodes)?;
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
fn link_bands(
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
pub(super) struct Capabilities {
    /// Its uplink at the start: [`Uplink::Up`] for a gateway (`gateway.uplink_enabled`), `None`
    /// otherwise.
    pub(super) uplink: Option<Uplink>,
    /// `node.mounting` in its settings: `mesh5` (radar, link events, jammers) needs `ground`.
    pub(super) mounting: Option<Mounting>,
    /// Its EUD's link at the start, if it has one.
    pub(super) eud: Option<EudLink>,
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
    #[error("node {0} is not one of the [[nodes]]: events and traffic name nodes with a fixed ID")]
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

/// Checks a timeline: every event's targets exist and can take it at its time. Returns each
/// problem with its event's index.
pub(super) fn check_timeline<I: Clone>(
    events: &Sorted<I>,
    end: Duration,
    nodes: &BTreeMap<NodeId, Capabilities>,
) -> Vec<(I, EventProblem)> {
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
    let mut problems = Vec::new();
    for (index, event) in &events.0 {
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

#[cfg(test)]
mod tests;
