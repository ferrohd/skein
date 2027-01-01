// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An `[[events]]` table as serde reads it; `Event::read` turns it into an event. A scenario reads
//! its targets as written (`NodeRef`), and each run resolves them into node IDs
//! ([`RawEvent::resolve`]), which the checks read.

use serde::Deserialize;
use skein_common::identity::NodeId;
use skein_common::radio::Band;
use skein_common::units::Dbm;

use crate::scenario::targets::{NodeRef, Resolve, TargetProblem};
use crate::units::{Attenuation, PositiveSeconds, Seconds};

/// An `[[events]]` table as serde reads it: the kind, then the fields of that kind. The names are
/// [`EventKind`](crate::scenario::EventKind)'s text forms (a test reads every kind). `N` is how it
/// names a node: as written, or resolved into an ID.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum RawEvent<N = NodeId> {
    NodeDown(OnNode<N>),
    NodeUp(OnNode<N>),
    Crash(OnNode<N>),
    Reboot(OnNode<N>),
    Radar(OnNode<N>),
    UplinkDown(OnNode<N>),
    UplinkUp(OnNode<N>),
    UplinkUnreachable(OnNode<N>),
    EudAttach(OnNode<N>),
    EudDetach(OnNode<N>),
    LinkCut(OnLink<N>),
    LinkRestore(OnLink<N>),
    LinkDegrade(OnDegrade<N>),
    LinkGray(OnLink<N>),
    JamBand(OnBand<N>),
}

/// An event on one node.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OnNode<N = NodeId> {
    pub(crate) at_s: Seconds,
    pub(crate) node: N,
}

/// An event on a link.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OnLink<N = NodeId> {
    pub(crate) at_s: Seconds,
    pub(crate) nodes: [N; 2],
    pub(crate) band: Option<Band>,
}

/// A link's degradation: an event on a link, with its strength.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OnDegrade<N = NodeId> {
    pub(crate) at_s: Seconds,
    pub(crate) nodes: [N; 2],
    pub(crate) band: Option<Band>,
    pub(crate) attenuation_db: Attenuation,
}

/// A jammer near a node on a band.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OnBand<N = NodeId> {
    pub(crate) at_s: Seconds,
    pub(crate) node: N,
    pub(crate) band: Band,
    pub(crate) interference_dbm: Dbm,
    pub(crate) duration_s: Option<PositiveSeconds>,
}

impl RawEvent<NodeRef> {
    /// The table with its targets resolved in a run.
    ///
    /// # Errors
    /// [`TargetProblem`] for the first target that names no node of the run.
    pub(crate) fn resolve(&self, run: &mut impl Resolve) -> Result<RawEvent, TargetProblem> {
        let mut on_node = |e: &OnNode<NodeRef>| -> Result<OnNode, TargetProblem> {
            Ok(OnNode {
                at_s: e.at_s,
                node: run.node(&e.node)?,
            })
        };
        Ok(match self {
            Self::NodeDown(e) => RawEvent::NodeDown(on_node(e)?),
            Self::NodeUp(e) => RawEvent::NodeUp(on_node(e)?),
            Self::Crash(e) => RawEvent::Crash(on_node(e)?),
            Self::Reboot(e) => RawEvent::Reboot(on_node(e)?),
            Self::Radar(e) => RawEvent::Radar(on_node(e)?),
            Self::UplinkDown(e) => RawEvent::UplinkDown(on_node(e)?),
            Self::UplinkUp(e) => RawEvent::UplinkUp(on_node(e)?),
            Self::UplinkUnreachable(e) => RawEvent::UplinkUnreachable(on_node(e)?),
            Self::EudAttach(e) => RawEvent::EudAttach(on_node(e)?),
            Self::EudDetach(e) => RawEvent::EudDetach(on_node(e)?),
            Self::LinkCut(e) => RawEvent::LinkCut(e.resolve(run)?),
            Self::LinkRestore(e) => RawEvent::LinkRestore(e.resolve(run)?),
            Self::LinkDegrade(e) => RawEvent::LinkDegrade(OnDegrade {
                at_s: e.at_s,
                nodes: link_ends(&e.nodes, run)?,
                band: e.band,
                attenuation_db: e.attenuation_db,
            }),
            Self::LinkGray(e) => RawEvent::LinkGray(e.resolve(run)?),
            Self::JamBand(e) => RawEvent::JamBand(OnBand {
                at_s: e.at_s,
                node: run.node(&e.node)?,
                band: e.band,
                interference_dbm: e.interference_dbm,
                duration_s: e.duration_s,
            }),
        })
    }
}

impl OnLink<NodeRef> {
    /// The table with its two nodes resolved.
    fn resolve(&self, run: &mut impl Resolve) -> Result<OnLink, TargetProblem> {
        Ok(OnLink {
            at_s: self.at_s,
            nodes: link_ends(&self.nodes, run)?,
            band: self.band,
        })
    }
}

/// A link's two nodes, resolved in order.
fn link_ends([a, b]: &[NodeRef; 2], run: &mut impl Resolve) -> Result<[NodeId; 2], TargetProblem> {
    Ok([run.node(a)?, run.node(b)?])
}
