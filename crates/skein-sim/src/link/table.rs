// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's links at one time (ADR-101): for each band, every ordered pair of nodes that run it,
//! where their tracks put them, with what the link budget gives. `skein-sim check --links` prints
//! it; S2.08 sets the links at t = 0 in wmediumd before the containers boot.

use std::time::Duration;

use skein_common::config::{BandPlan, BandVerdict, DownReason, NodeId};
use skein_common::regulatory::{Band, Khz};
use skein_common::tx_power::{TxCeiling, TxLevel, TxPower};
use strum::VariantArray as _;

use super::budget::{Antenna, Budget, NotFinite, Transmitter, budget};
use super::shadowing::link_draw;
use crate::scenario::{ImageConfig, Link, Position, Run};

/// What the card allows on the channel: 05 §2.3's `card_max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardMax {
    /// What the node's radio reports over nl80211 (hwsim reports the regdb's limit).
    Reported(TxLevel),
    /// Not known, as without radios (`skein-sim check`): the formula's other terms alone.
    Unknown,
}

/// The TX power a node sets on a band (05 §2.3), with the term that sets it; `None` when only the
/// card would limit it and its limit is [`CardMax::Unknown`].
#[must_use]
pub fn tx_power(ceiling: &TxCeiling, card: CardMax) -> Option<TxPower> {
    match card {
        CardMax::Reported(level) => Some(ceiling.with_card_max(level)),
        CardMax::Unknown => ceiling.without_card_max(),
    }
}

/// One direction of a link on a band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkRow {
    /// The band.
    pub band: Band,
    /// The transmitting node.
    pub from: NodeId,
    /// The receiving node.
    pub to: NodeId,
    /// What the link budget gives.
    pub outcome: Outcome,
}

/// What a direction of a link gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Its budget.
    Budget(Budget),
    /// Only the card limits the transmitter's power, and the card is not known yet.
    TxPowerAtRunTime,
    /// The two radios are on different channels: no link.
    OtherChannel,
    /// The budget is not a finite number (inputs at the edge of `f64`).
    NotFinite,
}

/// A run's links at one time, and the nodes left out of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkTable {
    /// Band by band, transmitter by transmitter, receiver by receiver, in ID order.
    pub rows: Vec<LinkRow>,
    /// Nodes that cannot read their configuration: no band runs, so they have no rows.
    pub unreadable: Vec<NodeId>,
}

/// A node's radio on a band, as the link budget needs it.
#[derive(Debug, Clone, Copy)]
struct Radio {
    node: NodeId,
    antenna: Antenna,
    power: Option<TxPower>,
    frequency: Khz,
}

impl Radio {
    fn new(node: NodeId, position: Position, plan: &BandPlan<'_>, card: CardMax) -> Self {
        let settings = plan.settings();
        Self {
            node,
            antenna: Antenna {
                position,
                gain: settings.antenna_gain(),
                feed_loss: settings.feed_loss(),
            },
            power: tx_power(plan.tx_ceiling(), card),
            frequency: plan.frequency(),
        }
    }
}

impl LinkTable {
    /// The links of `run` at `t` from its start, with the node image's configuration, whose
    /// radios' cards are [`CardMax::Unknown`].
    #[must_use]
    pub fn at(run: &Run, image: &ImageConfig, t: Duration) -> Self {
        let mut radios: Vec<(Band, Radio)> = Vec::new();
        let mut unreadable = Vec::new();
        for (node, run_node, assessment) in run.assess(image) {
            let position = run_node.track().position_at(t);
            for &band in Band::VARIANTS {
                match assessment.band(band) {
                    BandVerdict::Run(plan) => {
                        radios.push((band, Radio::new(node, position, &plan, CardMax::Unknown)));
                    }
                    // Both bands say so; the node is listed once.
                    BandVerdict::Down(DownReason::Unreadable) if band == Band::Mesh24 => {
                        unreadable.push(node);
                    }
                    BandVerdict::Down(_) => {}
                }
            }
        }
        let mut rows = Vec::new();
        for &band in Band::VARIANTS {
            let propagation = run.bands()[band];
            let on_band = || {
                radios
                    .iter()
                    .filter(move |(b, _)| *b == band)
                    .map(|(_, radio)| radio)
            };
            for tx in on_band() {
                for rx in on_band() {
                    let Some(link) = Link::new(tx.node, rx.node) else {
                        continue;
                    };
                    let outcome = if tx.frequency != rx.frequency {
                        Outcome::OtherChannel
                    } else if let Some(power) = tx.power {
                        let transmitter = Transmitter {
                            antenna: tx.antenna,
                            power: power.level().power(),
                        };
                        let z = link_draw(run.seed(), link);
                        match budget(propagation, tx.frequency, &transmitter, &rx.antenna, z) {
                            Ok(budget) => Outcome::Budget(budget),
                            Err(NotFinite) => Outcome::NotFinite,
                        }
                    } else {
                        Outcome::TxPowerAtRunTime
                    };
                    rows.push(LinkRow {
                        band,
                        from: tx.node,
                        to: rx.node,
                        outcome,
                    });
                }
            }
        }
        Self { rows, unreadable }
    }
}
