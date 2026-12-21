// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The links in wmediumd follow the nodes (08 §2.3, ADR-105): every link's SNR is set before the
//! containers boot, then every [`UPDATE_PERIOD`] and at each event that changes links (ADR-107),
//! each direction whose whole-dB SNR changed is set again ([`play`](super::events::play)). A
//! static scenario without link events sends nothing after t = 0.
//!
//! Only the directions the link budget gives are set: both ends' bands run on the same channel.
//! The others keep wmediumd's default SNR: hwsim keeps frames on their channel (08 §2.3), and a
//! band that is down has no interface. So do the pairs across bands, and a node's two radios.
//! What the scenario's events do to a link is part of the link plan at each time (ADR-107): a cut
//! link is set to [`CUT_SNR`].

use std::collections::BTreeMap;
use std::time::Duration;

use skein_common::config::NodeId;
use skein_common::regulatory::Band;

use super::plan::Radio;
use super::wserver::SnrUpdate;
use crate::link::{CUT_SNR, LinkPlan, Outcome, Snr};

/// How often the links follow the nodes: 10 Hz, the top of 08 §2.3's 1–10 Hz (ADR-105). A node at
/// 100 km/h moves 2.8 m between two updates.
pub const UPDATE_PERIOD: Duration = Duration::from_millis(100);

/// What the testbed sets in wmediumd: each direction's SNR as the link plan gives it at a time,
/// and what it last sent.
#[derive(Debug, Clone)]
pub struct LinkUpdates {
    plan: LinkPlan,
    sent: BTreeMap<(Band, NodeId, NodeId), Snr>,
}

impl LinkUpdates {
    /// Nothing sent yet: the first [`Self::changes_at`] gives every direction the budget gives.
    #[must_use]
    pub const fn new(plan: LinkPlan) -> Self {
        Self {
            plan,
            sent: BTreeMap::new(),
        }
    }

    /// The directions whose SNR at `t` from the start of the run is not the one last given, which
    /// are taken as sent.
    pub fn changes_at(&mut self, t: Duration) -> Vec<SnrUpdate> {
        let mut changes = Vec::new();
        for row in self.plan.at(t).rows {
            let snr = match row.outcome {
                Outcome::Budget(budget) => budget.snr(),
                Outcome::Cut => CUT_SNR,
                Outcome::TxPowerAtRunTime | Outcome::OtherChannel | Outcome::NotFinite => continue,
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
