// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the scenario's events do to the links at a time of the run (ADR-107): links cut, degraded
//! or gray, receivers jammed. It is a function of the run's timeline and the time alone, so
//! `skein-sim check --links --at` shows what the testbed sets. The testbed sets an event's links
//! when it does the event: at the event's own time, or, late, at the time it is done, with every
//! event in force by then (ADR-124).
//!
//! - **Cut** (`link_cut`): both directions at [`CUT_SNR`], until `link_restore`.
//! - **Degraded** (`link_degrade`): both directions with the attenuation on their path; the link
//!   still follows the nodes.
//! - **Gray** (`link_gray`): both directions with their budget's SNR, every unicast data frame
//!   lost (ADR-204); the link still follows the nodes.
//! - **Jammed** (`jam_band`): every direction into the node on the band, with the jammer's power
//!   added to the receiver's noise; the directions out of it keep theirs.
//!
//! An event is in force from its own time; a jammer until the time it ends, excluded. A link event
//! acts on the bands the scenario's check read for it ([`OnBands`](crate::scenario::OnBands)):
//! without `band`, those both its nodes run (ADR-107).

use std::collections::BTreeMap;
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::radio::Band;
use skein_common::units::Dbm;

use super::budget::{Impairment, LinkImpairment, Snr};
use crate::ids::Link;
use crate::scenario::{Action, LinkChange, Timeline};

/// The SNR of a cut link (ADR-107): 10 dB below the edge of wmediumd's model, which loses every
/// frame at an SNR of 0 dB or less (`get_error_prob_from_snr`, `per.c` of the pinned fork) and
/// drops group-addressed frames under −90 dBm (`CCA_THRESHOLD`: an SNR under 1 dB). It is the cut
/// of ADR-100 and of the VM test `wmediumd`, which no frame crossed.
pub const CUT_SNR: Snr = Snr::from_db(-10);

/// What the events do to one direction of a link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    /// Cut: it carries nothing.
    Cut,
    /// Its budget, with what the events add to it, if anything.
    Budget(Impairment),
}

/// The links the events cut, degrade or turn gray, and the receivers they jam, at one time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Impairments {
    links: BTreeMap<(Link, Band), LinkEffect>,
    /// The jammer's power at each jammed receiver.
    jams: BTreeMap<(NodeId, Band), Dbm>,
}

/// What the events do to both directions of a link on a band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkEffect {
    Cut,
    Impaired(LinkImpairment),
}

impl Impairments {
    /// What `timeline`'s events do at `t` from the start of the run: those at or before `t`, in
    /// its order.
    #[must_use]
    pub(crate) fn at(timeline: &Timeline, t: Duration) -> Self {
        let mut now = Self::default();
        for event in timeline.iter().take_while(|event| event.at <= t) {
            match event.action {
                Action::Link {
                    link,
                    bands,
                    change,
                } => {
                    for band in bands.bands() {
                        let key = (link, band);
                        match change {
                            LinkChange::Cut => {
                                now.links.insert(key, LinkEffect::Cut);
                            }
                            LinkChange::Degrade(attenuation) => {
                                let degraded = LinkImpairment::Degraded(attenuation);
                                now.links.insert(key, LinkEffect::Impaired(degraded));
                            }
                            LinkChange::Gray => {
                                now.links
                                    .insert(key, LinkEffect::Impaired(LinkImpairment::Gray));
                            }
                            LinkChange::Restore => {
                                now.links.remove(&key);
                            }
                        }
                    }
                }
                Action::Jam {
                    node,
                    band,
                    interference,
                    length,
                } => {
                    // Jammers on one node and band never overlap (ADR-092), so one that ended
                    // leaves no other in force.
                    if length.end(event.at).is_none_or(|end| t < end) {
                        now.jams.insert((node, band), interference);
                    } else {
                        now.jams.remove(&(node, band));
                    }
                }
                Action::Power { .. }
                | Action::Radar { .. }
                | Action::Uplink { .. }
                | Action::Eud { .. } => {}
            }
        }
        now
    }

    /// What they do to the direction `from` → `to` on `band`.
    #[must_use]
    pub(crate) fn on(&self, band: Band, from: NodeId, to: NodeId) -> Effect {
        let link = Link::new(from, to).and_then(|link| self.links.get(&(link, band)));
        let interference = self.jams.get(&(to, band)).copied();
        match link {
            Some(LinkEffect::Cut) => Effect::Cut,
            Some(&LinkEffect::Impaired(impairment)) => Effect::Budget(Impairment {
                link: Some(impairment),
                interference,
            }),
            None => Effect::Budget(Impairment {
                link: None,
                interference,
            }),
        }
    }
}
