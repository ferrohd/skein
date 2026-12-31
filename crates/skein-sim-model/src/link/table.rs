// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's links at one time (ADR-101): for each band, every ordered pair of nodes that run it,
//! where their tracks put them, with what the link budget gives and what the scenario's events do
//! to it then (ADR-107). `skein-sim check --links` prints it; the testbed sets the links in
//! wmediumd from it, at t = 0 before the containers boot, then as the nodes move and at each
//! event (ADR-105). A [`LinkPlan`] holds what stays fixed for the run; the testbed's is a
//! [`CardedLinkPlan`], with each radio's `card_max` as the radio reports it (05 §2.3).

use std::time::Duration;

use skein_common::config::{BandVerdict, DownReason};
use skein_common::identity::NodeId;
use skein_common::radio::{Band, Khz};
use skein_common::tx_power::{TxCeiling, TxLevel, TxPower};
use skein_common::units::{Db, Dbi};
use strum::VariantArray as _;
use thiserror::Error;

use super::budget::{Antenna, Budget, NotFinite, Transmitter, budget};
use super::impairments::{Effect, Impairments};
use super::shadowing::link_draw;
use crate::ids::{Link, Seed};
use crate::mobility::Track;
use crate::propagation::Bands;
use crate::scenario::{ImageConfig, Run, Timeline};

/// One direction of a link on a band, whose budget gives an `O`: an [`Outcome`], or a
/// [`CardedOutcome`] once every radio's `card_max` is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkRow<O = Outcome> {
    /// The band.
    pub band: Band,
    /// The transmitting node.
    pub from: NodeId,
    /// The receiving node.
    pub to: NodeId,
    /// What the link budget gives.
    pub outcome: O,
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

/// What a direction of a link gets once its transmitter's `card_max` is known: an [`Outcome`],
/// never [`Outcome::TxPowerAtRunTime`]. A link of a [`CardedLinkPlan`] waits for no TX power, so
/// code that would handle one does not compile:
///
/// ```compile_fail,E0599
/// use skein_sim_model::link::CardedOutcome;
/// fn at_run_time(outcome: CardedOutcome) -> bool {
///     matches!(outcome, CardedOutcome::TxPowerAtRunTime)
/// }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardedOutcome {
    /// Its budget, with what the events add to it.
    Budget(Budget),
    /// An event cut it: [`CUT_SNR`](super::CUT_SNR).
    Cut,
    /// The two radios are on different channels: no link.
    OtherChannel,
    /// The budget is not a finite number (inputs at the edge of `f64`).
    NotFinite,
}

impl From<CardedOutcome> for Outcome {
    fn from(outcome: CardedOutcome) -> Self {
        match outcome {
            CardedOutcome::Budget(budget) => Self::Budget(budget),
            CardedOutcome::Cut => Self::Cut,
            CardedOutcome::OtherChannel => Self::OtherChannel,
            CardedOutcome::NotFinite => Self::NotFinite,
        }
    }
}

/// A run's links at one time, and the nodes left out of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkTable<O = Outcome> {
    /// Band by band, transmitter by transmitter, receiver by receiver, in ID order.
    pub rows: Vec<LinkRow<O>>,
    /// Nodes that cannot read their configuration: no band runs, so they have no rows.
    pub unreadable: Vec<NodeId>,
}

/// A run's radios as the link budget sees them (ADR-101, ADR-105): what stays fixed for the run,
/// each node's track and each radio's antenna, TX power and frequency, and the run's events, so
/// the links at any time need only where the tracks put the nodes and what the events do then.
/// Each radio's TX power is a `P`: its [`TxCeiling`], 05 §2.3's formula without the card's term,
/// until [`LinkPlan::with_cards`] makes the plan a [`CardedLinkPlan`]. `P` is only ever
/// [`TxCeiling`] or [`TxPower`], as only [`LinkPlan::new`] and [`LinkPlan::with_cards`] build one.
#[derive(Debug, Clone)]
pub struct LinkPlan<P = TxCeiling> {
    /// Band by band, node by node in ID order: the radios whose band runs.
    radios: Vec<PlannedRadio<P>>,
    /// Nodes that cannot read their configuration.
    unreadable: Vec<NodeId>,
    bands: Bands,
    seed: Seed,
    events: Timeline,
}

/// A [`LinkPlan`] whose every radio's TX power has its card's `card_max` (05 §2.3), the testbed's:
/// its links are never [`Outcome::TxPowerAtRunTime`].
pub type CardedLinkPlan = LinkPlan<TxPower>;

/// A node's radio on a band whose band runs, as the link budget needs it, with its TX power `P`.
#[derive(Debug, Clone)]
struct PlannedRadio<P> {
    node: NodeId,
    band: Band,
    track: Track,
    gain: Dbi,
    feed_loss: Db,
    /// Its TX power (05 §2.3), or its ceiling until its `card_max` is known.
    power: P,
    frequency: Khz,
    /// The BSS's basic rates (Mb/s) (the profile's `basic_rates_mbps`, 04 §4.1).
    basic_rates: Vec<u64>,
}

/// A radio of a [`LinkPlan`] whose `card_max` [`LinkPlan::with_cards`] was not given, as none was
/// read for it: without it, the radio's TX power is not known (05 §2.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("no card_max read for node {node}'s {band} radio ({frequency} MHz)")]
pub struct CardMaxMissing {
    /// The radio's node.
    pub node: NodeId,
    /// The radio's band.
    pub band: Band,
    /// The centre of the radio's channel.
    pub frequency: Khz,
}

impl LinkPlan {
    /// The radios of `run` with the node image's configuration, each with its TX ceiling until
    /// [`Self::with_cards`].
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
                            power: *plan.tx_ceiling(),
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

    /// The same plan with each radio's TX power, its `card_max` as `card` gives it (05 §2.3).
    ///
    /// # Errors
    /// [`CardMaxMissing`] for the first radio, in the plan's order, whose `card_max` `card` does
    /// not give.
    pub fn with_cards(
        self,
        mut card: impl FnMut(NodeId, Band) -> Option<TxLevel>,
    ) -> Result<CardedLinkPlan, CardMaxMissing> {
        let Self {
            radios,
            unreadable,
            bands,
            seed,
            events,
        } = self;
        let radios = radios
            .into_iter()
            .map(|radio| {
                let PlannedRadio {
                    node,
                    band,
                    track,
                    gain,
                    feed_loss,
                    power: ceiling,
                    frequency,
                    basic_rates,
                } = radio;
                let card_max = card(node, band).ok_or(CardMaxMissing {
                    node,
                    band,
                    frequency,
                })?;
                Ok(PlannedRadio {
                    node,
                    band,
                    track,
                    gain,
                    feed_loss,
                    power: ceiling.with_card_max(card_max),
                    frequency,
                    basic_rates,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(LinkPlan {
            radios,
            unreadable,
            bands,
            seed,
            events,
        })
    }

    /// The links at `t` from the start of the run: [`Outcome::TxPowerAtRunTime`] where only the
    /// card would limit the transmitter's power.
    #[must_use]
    pub fn at(&self, t: Duration) -> LinkTable {
        self.table(t, |ceiling| {
            ceiling.without_card_max().ok_or(Outcome::TxPowerAtRunTime)
        })
    }
}

impl CardedLinkPlan {
    /// The links at `t` from the start of the run.
    #[must_use]
    pub fn at(&self, t: Duration) -> LinkTable<CardedOutcome> {
        self.table(t, |&power| Ok(power))
    }
}

impl<P> LinkPlan<P> {
    /// The links at `t` from the start of the run, each transmitter at the TX power `power` gives
    /// from its `P`, or each of its links with the outcome it gives instead.
    fn table<O: From<CardedOutcome>>(
        &self,
        t: Duration,
        power: impl Fn(&P) -> Result<TxPower, O>,
    ) -> LinkTable<O> {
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
                        CardedOutcome::OtherChannel.into()
                    } else if let Effect::Budget(impairment) = effect {
                        match power(&tx.power) {
                            Ok(power) => {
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
                                    Ok(budget) => CardedOutcome::Budget(budget).into(),
                                    Err(NotFinite) => CardedOutcome::NotFinite.into(),
                                }
                            }
                            Err(outcome) => outcome,
                        }
                    } else {
                        CardedOutcome::Cut.into()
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

impl<P> PlannedRadio<P> {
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
    /// The links of `run` at `t` from its start, with the node image's configuration and no
    /// radio's `card_max`, and what its events do to them then.
    #[must_use]
    pub fn at(run: &Run, image: &ImageConfig, t: Duration) -> Self {
        LinkPlan::new(run, image).at(t)
    }
}
