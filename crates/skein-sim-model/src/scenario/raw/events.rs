// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! An `[[events]]` table as serde reads it; `Event::read` turns it into an event.

use serde::Deserialize;
use skein_common::identity::NodeId;
use skein_common::regulatory::Band;
use skein_common::units::Dbm;

use crate::units::{Attenuation, PositiveSeconds, Seconds};

/// An `[[events]]` table as serde reads it: the kind, then the fields of that kind. The names are
/// [`EventKind`](crate::scenario::EventKind)'s text forms (a test reads every kind).
#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum RawEvent {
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
pub(crate) struct OnNode {
    pub(crate) at_s: Seconds,
    pub(crate) node: NodeId,
}

/// An event on a link.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OnLink {
    pub(crate) at_s: Seconds,
    pub(crate) nodes: [NodeId; 2],
    pub(crate) band: Option<Band>,
}

/// A link's degradation: an event on a link, with its strength.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OnDegrade {
    pub(crate) at_s: Seconds,
    pub(crate) nodes: [NodeId; 2],
    pub(crate) band: Option<Band>,
    pub(crate) attenuation_db: Attenuation,
}

/// A jammer near a node on a band.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OnBand {
    pub(crate) at_s: Seconds,
    pub(crate) node: NodeId,
    pub(crate) band: Band,
    pub(crate) interference_dbm: Dbm,
    pub(crate) duration_s: Option<PositiveSeconds>,
}
