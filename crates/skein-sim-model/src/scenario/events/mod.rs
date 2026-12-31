// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Events (08 §2.4, ADR-092, ADR-107): what happens to nodes, links and bands during a run, and
//! the checks that make a timeline possible: a node goes down only while it runs, an uplink comes
//! back only after it went, a link is restored only after it was cut or degraded.

use std::fmt;
use std::ops::Deref;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::Band;
use skein_common::units::Dbm;
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};

use crate::ids::Link;
use crate::units::{Attenuation, PositiveSeconds};

pub(super) mod check;
pub(super) mod state;

/// An event kind. The text form is its name in a scenario file (`kind = "…"`).
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(try_from = "String")]
pub enum EventKind {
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

impl TryFrom<String> for EventKind {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl TextForm for EventKind {
    const WHAT: &'static str = "event kind";
}

/// Something that happens at a time of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    /// When, from the start of the run.
    pub at: Duration,
    /// What.
    pub action: Action,
}

/// What an event does.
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
pub enum JamLength {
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
    pub const fn kind(&self) -> EventKind {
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

/// A run's events in time order, file order within a time: only the timeline's check makes one
/// with events, once every one of the scenario's events passed it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Timeline(Vec<Event>);

impl Deref for Timeline {
    type Target = [Event];

    fn deref(&self) -> &[Event] {
        &self.0
    }
}

impl<'a> IntoIterator for &'a Timeline {
    type Item = &'a Event;
    type IntoIter = std::slice::Iter<'a, Event>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// The bands a link event acts on, as the scenario's check reads them: the band it names, or
/// without `band` the bands both its nodes run (ADR-107), `mesh5` only between `ground` nodes (05).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnBands {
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

/// A change of an EUD's link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EudChange {
    /// Plugged in.
    Attach,
    /// Unplugged.
    Detach,
}

/// A change of a link on a band.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(LinkChangeKind),
    derive(VariantArray),
    doc = "The kind of a [`LinkChange`], without its attenuation: what `events.csv` says of it."
)]
pub enum LinkChange {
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
            Self::Cut => LinkChangeKind::Cut.event(),
            Self::Restore => LinkChangeKind::Restore.event(),
            Self::Degrade(_) => LinkChangeKind::Degrade.event(),
        }
    }
}

impl LinkChangeKind {
    /// The kind of the event that makes it.
    #[must_use]
    pub const fn event(self) -> EventKind {
        match self {
            Self::Cut => EventKind::LinkCut,
            Self::Restore => EventKind::LinkRestore,
            Self::Degrade => EventKind::LinkDegrade,
        }
    }
}

#[cfg(test)]
mod tests;
