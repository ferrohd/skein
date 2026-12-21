// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's links at one time (ADR-101): for each band, every ordered pair of nodes that run it,
//! where their tracks put them, with what the link budget gives. `skein-sim check --links` prints
//! it; S2.08 sets the links at t = 0 in wmediumd before the containers boot.

use std::time::Duration;

use skein_common::config::{BandSettings, BandVerdict, NodeId};
use skein_common::regulatory::{Band, Khz};
use skein_common::tx_power::{TxCeiling, TxLevel};
use skein_common::units::Dbm;
use strum::VariantArray as _;

use super::budget::{Antenna, Budget, Transmitter, budget};
use super::shadowing::link_draw;
use crate::scenario::{ImageConfig, Position, Run};

/// What the card allows on the channel: 05 §2.3's `card_max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardMax {
    /// What the node's radio reports over nl80211 (hwsim reports the regdb's limit).
    Reported(TxLevel),
    /// Not known, as without radios (`skein-sim check`): the formula's other terms alone.
    Unknown,
}

/// The TX power a node sets on a band (05 §2.3), whole dBm as radiod sets it; `None` when only
/// the card limits it and its limit is [`CardMax::Unknown`].
#[must_use]
pub fn tx_power(ceiling: &TxCeiling, card: CardMax) -> Option<Dbm> {
    let card = match card {
        CardMax::Reported(level) => level,
        CardMax::Unknown => {
            ceiling.bound()?;
            // Above every term the formula can have, so the others decide.
            TxLevel::from_dbm(u8::MAX)
        }
    };
    Some(ceiling.with_card_max(card).level().power())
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
    /// The two nodes use different channels (different mesh names): no link.
    OtherChannel,
}

/// A run's links at one time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkTable {
    /// Band by band, transmitter by transmitter, receiver by receiver, in ID order.
    pub rows: Vec<LinkRow>,
}

/// A node's radio on a band, as the link budget needs it.
#[derive(Debug, Clone, Copy)]
struct Radio {
    node: NodeId,
    antenna: Antenna,
    power: Option<Dbm>,
    frequency: Khz,
}

impl Radio {
    fn new(
        node: NodeId,
        position: Position,
        settings: BandSettings,
        ceiling: &TxCeiling,
        card: CardMax,
        frequency: Khz,
    ) -> Self {
        Self {
            node,
            antenna: Antenna {
                position,
                gain: settings.antenna_gain(),
                feed_loss: settings.feed_loss(),
            },
            power: tx_power(ceiling, card),
            frequency,
        }
    }
}

impl LinkTable {
    /// The links of `run` at `t` from its start, with the node image's configuration, whose
    /// radios' cards are [`CardMax::Unknown`].
    #[must_use]
    pub fn at(run: &Run, image: &ImageConfig, t: Duration) -> Self {
        let mut radios: Vec<(Band, Radio)> = Vec::new();
        for ((&node, run_node), (_, assessment)) in run.nodes().iter().zip(run.assess(image)) {
            let position = run_node.track().position_at(t);
            let card = CardMax::Unknown;
            if let BandVerdict::Run(plan) = assessment.mesh24() {
                let frequency = plan.rules().channel().centre();
                let radio = Radio::new(
                    node,
                    position,
                    plan.settings(),
                    plan.tx_ceiling(),
                    card,
                    frequency,
                );
                radios.push((Band::Mesh24, radio));
            }
            if let BandVerdict::Run(plan) = assessment.mesh5() {
                let frequency = plan.pair_sequence().operating().primary().centre();
                let radio = Radio::new(
                    node,
                    position,
                    plan.settings(),
                    plan.tx_ceiling(),
                    card,
                    frequency,
                );
                radios.push((Band::Mesh5, radio));
            }
        }
        let mut rows = Vec::new();
        for &band in Band::VARIANTS {
            let propagation = run.bands().get(band);
            let on_band = || {
                radios
                    .iter()
                    .filter(move |(b, _)| *b == band)
                    .map(|(_, radio)| radio)
            };
            for tx in on_band() {
                for rx in on_band().filter(|rx| rx.node != tx.node) {
                    let outcome = if tx.frequency != rx.frequency {
                        Outcome::OtherChannel
                    } else if let Some(power) = tx.power {
                        let transmitter = Transmitter {
                            antenna: tx.antenna,
                            power,
                        };
                        let z = link_draw(run.seed(), tx.node, rx.node);
                        Outcome::Budget(budget(
                            propagation,
                            tx.frequency,
                            &transmitter,
                            &rx.antenna,
                            z,
                        ))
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
        Self { rows }
    }
}
