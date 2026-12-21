// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The links in wmediumd follow the nodes (08 §2.3, ADR-105): every link's SNR is set before the
//! containers boot, then every [`UPDATE_PERIOD`] each direction whose whole-dB SNR changed is set
//! again. A static scenario sends nothing after t = 0.
//!
//! Only the directions the link budget gives are set: both ends' bands run on the same channel.
//! The others keep wmediumd's default SNR: hwsim keeps frames on their channel (08 §2.3), and a
//! band that is down has no interface. So do the pairs across bands, and a node's two radios.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::time::Duration;

use skein_common::config::NodeId;
use skein_common::regulatory::Band;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::debug;

use super::plan::Radio;
use super::ports::{Air, PortError};
use super::wserver::SnrUpdate;
use crate::link::{LinkPlan, Outcome, Snr};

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
            let Outcome::Budget(budget) = row.outcome else {
                continue;
            };
            let snr = budget.snr();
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

/// Keeps `air`'s links following the nodes from `start`, the run's t = 0: every [`UPDATE_PERIOD`],
/// the changes [`LinkUpdates::changes_at`] gives. A tick missed while updates were sent is
/// skipped, not made up. Returns only when an update fails.
///
/// # Errors
/// The [`PortError`] of the first update that fails.
pub async fn follow<A: Air + Send>(
    air: &mut A,
    links: &mut LinkUpdates,
    start: Instant,
) -> Result<Infallible, PortError> {
    // The first tick one period after t = 0, whose links were set before the containers booted.
    let first = start.checked_add(UPDATE_PERIOD).unwrap_or(start);
    let mut ticks = tokio::time::interval_at(first, UPDATE_PERIOD);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        let now = ticks.tick().await;
        let changes = links.changes_at(now.saturating_duration_since(start));
        if !changes.is_empty() {
            debug!(changes = changes.len(), "links follow the nodes");
            air.set(&changes).await?;
        }
    }
}

#[cfg(test)]
mod tests;
