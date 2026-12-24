// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's links at one time (ADR-101): for each band, every ordered pair of nodes that run it,
//! where their tracks put them, with what the link budget gives and what the scenario's events do
//! to it then (ADR-107). `skein-sim check --links` prints it; the testbed sets the links in
//! wmediumd from it, at t = 0 before the containers boot, then as the nodes move and at each
//! event (ADR-105). A [`LinkPlan`] holds what stays fixed for the run.

use std::time::Duration;

use skein_common::config::{BandVerdict, DownReason};
use skein_common::identity::NodeId;
use skein_common::regulatory::{Band, Khz};
use skein_common::tx_power::{TxCeiling, TxLevel, TxPower};
use skein_common::units::{Db, Dbi};
use strum::VariantArray as _;

use super::budget::{Antenna, Budget, NotFinite, Transmitter, budget};
use super::impairments::{Effect, Impairments};
use super::shadowing::link_draw;
use crate::ids::{Link, Seed};
use crate::mobility::Track;
use crate::propagation::Bands;
use crate::scenario::{ImageConfig, Run, Timeline};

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
pub(crate) fn tx_power(ceiling: &TxCeiling, card: CardMax) -> Option<TxPower> {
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
    /// Its budget, with what the events add to it.
    Budget(Budget),
    /// An event cut it: [`CUT_SNR`](super::CUT_SNR).
    Cut,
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

/// A run's radios as the link budget sees them (ADR-101, ADR-105): what stays fixed for the run,
/// each node's track and each radio's antenna, TX power and frequency, and the run's events, so
/// the links at any time need only where the tracks put the nodes and what the events do then.
#[derive(Debug, Clone)]
pub struct LinkPlan {
    /// Band by band, node by node in ID order: the radios whose band runs.
    radios: Vec<PlannedRadio>,
    /// Nodes that cannot read their configuration.
    unreadable: Vec<NodeId>,
    bands: Bands,
    seed: Seed,
    events: Timeline,
}

/// A node's radio on a band whose band runs, as the link budget needs it.
#[derive(Debug, Clone)]
struct PlannedRadio {
    node: NodeId,
    band: Band,
    track: Track,
    gain: Dbi,
    feed_loss: Db,
    ceiling: TxCeiling,
    card: CardMax,
    frequency: Khz,
    /// The BSS's basic rates (Mb/s) (the profile's `basic_rates_mbps`, 04 §4.1).
    basic_rates: Vec<u64>,
}

impl LinkPlan {
    /// The radios of `run` with the node image's configuration, whose cards are
    /// [`CardMax::Unknown`] until [`Self::with_cards`].
    #[must_use]
    pub fn new(run: &Run, image: &ImageConfig) -> Self {
        let mut radios = Vec::new();
        let mut unreadable = Vec::new();
        let nodes: Vec<_> = run.assess(image).collect();
        for &band in Band::VARIANTS {
            for (node, run_node, assessment) in &nodes {
                match assessment.band(band) {
                    BandVerdict::Run(plan) => {
                        let settings = plan.settings();
                        radios.push(PlannedRadio {
                            node: *node,
                            band,
                            track: run_node.track().clone(),
                            gain: settings.antenna_gain(),
                            feed_loss: settings.feed_loss(),
                            ceiling: *plan.tx_ceiling(),
                            card: CardMax::Unknown,
                            frequency: plan.frequency(),
                            basic_rates: plan
                                .link()
                                .settings()
                                .basic_rates_mbps()
                                .iter()
                                .map(|rate| rate.get())
                                .collect(),
                        });
                    }
                    // Both bands say so; the node is listed once.
                    BandVerdict::Down(DownReason::Unreadable) if band == Band::Mesh24 => {
                        unreadable.push(*node);
                    }
                    BandVerdict::Down(_) => {}
                }
            }
        }
        Self {
            radios,
            unreadable,
            bands: *run.bands(),
            seed: run.seed(),
            events: run.events().clone(),
        }
    }

    /// No radios: the plan of the testbed's tests that need no links (feature `test-util`).
    #[cfg(any(test, feature = "test-util"))]
    pub fn none() -> Self {
        Self {
            radios: Vec::new(),
            unreadable: Vec::new(),
            bands: Bands::new(
                crate::propagation::Propagation::placeholder(Band::Mesh24),
                crate::propagation::Propagation::placeholder(Band::Mesh5),
            ),
            seed: Seed::from(0),
            events: Timeline::default(),
        }
    }

    /// The radios whose band runs, with the frequency each uses: those whose `card_max`
    /// (05 §2.3) matters.
    pub fn channels(&self) -> impl Iterator<Item = (NodeId, Band, Khz)> + '_ {
        self.radios
            .iter()
            .map(|radio| (radio.node, radio.band, radio.frequency))
    }

    /// The radios whose band runs, with the BSS's basic rates (Mb/s) each uses: those its ACKs go
    /// at (ADR-112).
    pub fn basic_rates(&self) -> impl Iterator<Item = (NodeId, Band, &[u64])> + '_ {
        self.radios
            .iter()
            .map(|radio| (radio.node, radio.band, radio.basic_rates.as_slice()))
    }

    /// The same plan with each radio's `card_max` as `card` gives it.
    #[must_use]
    pub fn with_cards(mut self, card: impl Fn(NodeId, Band) -> CardMax) -> Self {
        for radio in &mut self.radios {
            radio.card = card(radio.node, radio.band);
        }
        self
    }

    /// The links at `t` from the start of the run.
    #[must_use]
    pub fn at(&self, t: Duration) -> LinkTable {
        let impairments = Impairments::at(&self.events, t);
        let mut rows = Vec::new();
        for &band in Band::VARIANTS {
            let propagation = self.bands[band];
            let on_band = || self.radios.iter().filter(move |radio| radio.band == band);
            for tx in on_band() {
                let from = tx.antenna(t);
                for rx in on_band() {
                    let Some(link) = Link::new(tx.node, rx.node) else {
                        continue;
                    };
                    let effect = impairments.on(band, tx.node, rx.node);
                    let outcome = if tx.frequency != rx.frequency {
                        Outcome::OtherChannel
                    } else if let Effect::Budget(impairment) = effect {
                        if let Some(power) = tx_power(&tx.ceiling, tx.card) {
                            let transmitter = Transmitter {
                                antenna: from,
                                power: power.level().power(),
                            };
                            let z = link_draw(self.seed, link);
                            let rx = rx.antenna(t);
                            match budget(
                                propagation,
                                tx.frequency,
                                &transmitter,
                                &rx,
                                z,
                                impairment,
                            ) {
                                Ok(budget) => Outcome::Budget(budget),
                                Err(NotFinite) => Outcome::NotFinite,
                            }
                        } else {
                            Outcome::TxPowerAtRunTime
                        }
                    } else {
                        Outcome::Cut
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
        LinkTable {
            rows,
            unreadable: self.unreadable.clone(),
        }
    }
}

impl PlannedRadio {
    /// Its antenna where the node's track puts it at `t`.
    fn antenna(&self, t: Duration) -> Antenna {
        Antenna {
            position: self.track.position_at(t),
            gain: self.gain,
            feed_loss: self.feed_loss,
        }
    }
}

impl LinkTable {
    /// The links of `run` at `t` from its start, with the node image's configuration, whose
    /// radios' cards are `CardMax::Unknown`, and what its events do to them then.
    #[must_use]
    pub fn at(run: &Run, image: &ImageConfig, t: Duration) -> Self {
        LinkPlan::new(run, image).at(t)
    }
}
