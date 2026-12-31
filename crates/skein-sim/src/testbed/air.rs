// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The links in wmediumd follow the nodes (08 §2.3, ADR-105): every link's SNR is set before the
//! containers boot, then every [`UPDATE_PERIOD`] and at each event that changes links (ADR-107),
//! each direction whose whole-dB SNR changed is set again ([`play`](super::events::play)). A
//! static scenario without link events sends nothing after t = 0.
//!
//! Each set is the link plan at the run's time it is made, and what was sent never goes back to an
//! earlier time (ADR-124): one would take the moving nodes back, and undo the events in force
//! since, a cut link coming back until the next tick.
//!
//! Every direction of a pair of radios whose bands run on one channel is set, and no other: the
//! pairs across bands, those with a radio whose band is down, and those between channels are cut
//! for the run by wmediumd's configuration ([`WmediumdConfig`], ADR-125, ADR-130), so they are cut
//! whatever happens to their nodes. A direction is set to its budget's SNR, or to [`CUT_SNR`]:
//! - when an event cuts it: what the scenario's events do to a link is part of the link plan at
//!   each time (ADR-107);
//! - while either node is off (ADR-108), from its power-off until its power-on: wmediumd decides a
//!   frame's acknowledgement from its link alone, so a link left up to a radio that is gone would
//!   acknowledge frames nobody received;
//! - while its budget is no finite number (ADR-130): where the tracks put the nodes can take it
//!   there and back during a run, and no signal gets through an infinite loss.
//!
//! [`WmediumdConfig`]: super::wmediumd::WmediumdConfig

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_common::radio::Band;
use skein_sim_model::link::{CUT_SNR, CardedLinkPlan, CardedOutcome, Snr};
use tracing::debug;

use super::plan::Radio;
use super::wserver::SnrUpdate;

/// How often the links follow the nodes: 10 Hz, the top of 08 §2.3's 1–10 Hz (ADR-105). A node at
/// 100 km/h moves 2.8 m between two updates.
pub(crate) const UPDATE_PERIOD: Duration = Duration::from_millis(100);

/// What the testbed sets in wmediumd: each direction's SNR as the link plan gives it at a time,
/// with the nodes that are off cut, and what it last sent, the plan of a time that only moves
/// forward. The plan has every radio's `card_max`, so every direction it sets has its budget's SNR
/// or a cut, never wmediumd's default.
#[derive(Debug, Clone)]
pub(crate) struct LinkUpdates {
    plan: CardedLinkPlan,
    sent: BTreeMap<(Band, NodeId, NodeId), Snr>,
    /// The run's time `sent` is the plan of: the latest asked for.
    at: Duration,
    /// The nodes that are off, whose links are cut.
    off: BTreeSet<NodeId>,
}

impl LinkUpdates {
    /// Nothing sent yet, every node on: the first [`Self::changes_at`] gives every direction of
    /// every pair of radios on one channel.
    #[must_use]
    pub(crate) const fn new(plan: CardedLinkPlan) -> Self {
        Self {
            plan,
            sent: BTreeMap::new(),
            at: Duration::ZERO,
            off: BTreeSet::new(),
        }
    }

    /// `node` is off: its links are cut from the next [`Self::changes_at`].
    pub(crate) fn power_off(&mut self, node: NodeId) {
        self.off.insert(node);
    }

    /// `node` is on again: its links follow the plan from the next [`Self::changes_at`].
    pub(crate) fn power_on(&mut self, node: NodeId) {
        self.off.remove(&node);
    }

    /// The directions whose SNR at `t` from the start of the run is not the one last given, which
    /// are taken as sent. A `t` before the time last asked for is that time: what was sent never
    /// goes back (ADR-124).
    pub(crate) fn changes_at(&mut self, t: Duration) -> Vec<SnrUpdate> {
        if t < self.at {
            debug!(
                asked_s = t.as_secs_f64(),
                at_s = self.at.as_secs_f64(),
                "links kept at a later time"
            );
        }
        self.at = self.at.max(t);
        let mut changes = Vec::new();
        for row in self.plan.at(self.at).rows {
            let off = self.off.contains(&row.from) || self.off.contains(&row.to);
            let snr = match row.outcome {
                CardedOutcome::Budget(budget) if !off => budget.snr(),
                CardedOutcome::Budget(_) | CardedOutcome::Cut | CardedOutcome::NotFinite => CUT_SNR,
                // Other channels are wmediumd's configuration's to cut, for the run.
                CardedOutcome::OtherChannel => continue,
            };
            if self.sent.insert((row.band, row.from, row.to), snr) != Some(snr) {
                changes.push(SnrUpdate {
                    from: Radio::new(row.from, row.band).address(),
                    to: Radio::new(row.to, row.band).address(),
                    snr,
                });
            }
        }
        changes
    }
}

#[cfg(test)]
pub(super) mod tests;
