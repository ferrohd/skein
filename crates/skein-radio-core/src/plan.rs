// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The plan (ADR-175 item 4): from the whole desired and observed state, never from what woke the
//! core, what radiod does to each band, in order, each action with its reason.
//!
//! Each band is planned alone, so a band its verdict keeps down, or whose action fails, takes no
//! other band with it (B16, 05 §5.4); the shell runs each band's actions in order and stops that
//! band's at its first failure. A band's actions come in 05 §5.2's order: stop, the regdomain
//! (step 2), start (step 5), the TX power (step 6). One function, `in_order`, sets that order, so
//! the Decide row on TX power before the mesh join (12 §5) changes one place.
//!
//! What a band's plan compares (ADR-115's follow-up): the desired plan with the one radiod started
//! the band with, part by part ([`PlanChange`]), the passphrase by
//! [`Passphrase::is_same_as`](skein_common::config::Passphrase::is_same_as), as no read-back shows
//! it and plans have no `Eq`. A change of any part starts the band again; the antenna data and the
//! power request only change the TX power (05 §5.3). Readings are compared exactly (ADR-183
//! item 5).

use std::fmt;
use std::time::Instant;

use skein_common::config::{self, BandVerdict, DownReason, Mesh5Plan, Mesh24Plan};
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use skein_common::regulatory::{Band, PerBand, Regdomain};
use skein_common::tx_power::{TxCeiling, TxLevel, TxPower};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};

use crate::desired::Desired;
use crate::observed::{Applied, MeshLink, Observed, ObservedBand, Reading, Readings};

mod reason;

pub use reason::{
    Changes, PlanChange, RegdomainReason, RegdomainReasonKind, Settled, SettledKind, StartReason,
    StartReasonKind, StopReason, StopReasonKind, TxPowerReason, TxPowerReasonKind,
};

/// One action on a band, with its reason. `P` is the band's plan: [`Mesh24Plan`] or [`Mesh5Plan`],
/// which only the validator builds, so a start carries its proofs (`Mesh5Plan` the `ground`
/// mounting's); `()` where the plan is left out, as in the status.
#[derive(Debug, Clone, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(BandActionKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`BandAction`]. The text form is its label."
)]
pub enum BandAction<P> {
    /// Set the regdomain (05 §5.2 step 2). Most drivers share cfg80211's country between their
    /// bands; each band that needs it lists it, so its actions stand alone (B16), and setting it
    /// again changes nothing.
    #[strum_discriminants(strum(to_string = "set-regdomain"))]
    SetRegdomain {
        /// The profile's regdomain.
        regdomain: Regdomain,
        /// Why.
        reason: RegdomainReason,
    },
    /// Tear the band down: its mesh, its `wpa_supplicant` and its interface (05 §5.3, §5.4).
    #[strum_discriminants(strum(to_string = "stop"))]
    Stop {
        /// Why.
        reason: StopReason,
    },
    /// Start the band with this plan: its interface, its `wpa_supplicant` and the mesh (05 §5.2
    /// step 5). `mesh5`'s CAC and the proof it gives come with S3.06.
    #[strum_discriminants(strum(to_string = "start"))]
    Start {
        /// The validator's plan.
        plan: P,
        /// Why.
        reason: StartReason,
    },
    /// Set the band's TX power to the formula's level (05 §2.3, §5.2 step 6).
    #[strum_discriminants(strum(to_string = "set-tx-power"))]
    SetTxPower {
        /// The formula's result: the level to set, the term that limits it, the estimated EIRP.
        power: TxPower,
        /// Why.
        reason: TxPowerReason,
    },
}

impl TextForm for BandActionKind {
    const WHAT: &'static str = "band action";
}

impl<P> BandAction<P> {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(&self) -> BandActionKind {
        self.into()
    }

    /// The same action without its plan: what the status shows of it.
    #[must_use]
    pub fn without_plan(&self) -> BandAction<()> {
        match self {
            Self::SetRegdomain { regdomain, reason } => BandAction::SetRegdomain {
                regdomain: *regdomain,
                reason: *reason,
            },
            Self::Stop { reason } => BandAction::Stop {
                reason: reason.clone(),
            },
            Self::Start { plan: _, reason } => BandAction::Start {
                plan: (),
                reason: reason.clone(),
            },
            Self::SetTxPower { power, reason } => BandAction::SetTxPower {
                power: *power,
                reason: *reason,
            },
        }
    }
}

impl<P> fmt::Display for BandAction<P> {
    /// Its label, what it sets, and why: `set-tx-power 13 dBm: recorded-differs (15 dBm)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::SetRegdomain { regdomain, reason } => write!(f, "{kind} {regdomain}: {reason}"),
            Self::Stop { reason } => write!(f, "{kind}: {reason}"),
            Self::Start { plan: _, reason } => write!(f, "{kind}: {reason}"),
            Self::SetTxPower { power, reason } => write!(f, "{kind} {}: {reason}", power.level()),
        }
    }
}

/// What the plan does to one band: nothing, and why, or its actions in order. `P` as in
/// [`BandAction`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BandSteps<P> {
    /// Nothing to do.
    Settled(Settled),
    /// These actions, in order: the shell stops at the first that fails, and runs none after it
    /// on this band (ADR-175 item 4).
    Act(NonEmpty<BandAction<P>>),
}

impl<P> BandSteps<P> {
    /// The actions, in order; none for a settled band.
    #[must_use]
    pub fn actions(&self) -> &[BandAction<P>] {
        match self {
            Self::Settled(_) => &[],
            Self::Act(actions) => actions.as_slice(),
        }
    }

    /// The actions, in order, for the shell to run.
    #[must_use]
    pub fn into_actions(self) -> Vec<BandAction<P>> {
        match self {
            Self::Settled(_) => Vec::new(),
            Self::Act(actions) => actions.into_vec(),
        }
    }

    /// The same steps without the plan: what the status shows of them.
    #[must_use]
    pub fn without_plan(&self) -> BandSteps<()> {
        match self {
            Self::Settled(settled) => BandSteps::Settled(settled.clone()),
            Self::Act(actions) => BandSteps::Act(actions.mapped_ref(BandAction::without_plan)),
        }
    }

    /// The actions as a list, or the band's reason for having none.
    fn steps_or_settled(actions: Vec<BandAction<P>>, settled: Settled) -> Self {
        NonEmpty::try_from_vec(actions).map_or(Self::Settled(settled), Self::Act)
    }
}

/// What radiod does to each band, in order, each action with its reason (ADR-175 item 4). Each
/// band's actions stand alone (B16).
#[must_use = "a plan does nothing until the shell runs it"]
#[derive(Debug, Clone)]
pub struct Plan {
    made_at: Instant,
    mesh24: BandSteps<Mesh24Plan>,
    mesh5: BandSteps<Mesh5Plan>,
}

impl Plan {
    /// When it was made.
    pub const fn made_at(&self) -> Instant {
        self.made_at
    }

    /// What it does to `mesh24`.
    pub const fn mesh24(&self) -> &BandSteps<Mesh24Plan> {
        &self.mesh24
    }

    /// What it does to `mesh5`.
    pub const fn mesh5(&self) -> &BandSteps<Mesh5Plan> {
        &self.mesh5
    }

    /// Each band's steps, for the shell to run.
    pub fn into_bands(self) -> (BandSteps<Mesh24Plan>, BandSteps<Mesh5Plan>) {
        (self.mesh24, self.mesh5)
    }

    /// Each band's steps without the plans: what the status shows of them.
    pub fn without_plans(&self) -> PerBand<BandSteps<()>> {
        PerBand::new(self.mesh24.without_plan(), self.mesh5.without_plan())
    }

    /// Whether it acts at all, and on which bands.
    pub fn extent(&self) -> Extent {
        match (&self.mesh24, &self.mesh5) {
            (BandSteps::Settled(mesh24), BandSteps::Settled(mesh5)) => {
                Extent::Settled(PerBand::new(mesh24.clone(), mesh5.clone()))
            }
            (BandSteps::Act(_), BandSteps::Settled(_)) => {
                Extent::Acting(NonEmpty::new(Band::Mesh24))
            }
            (BandSteps::Settled(_), BandSteps::Act(_)) => {
                Extent::Acting(NonEmpty::new(Band::Mesh5))
            }
            (BandSteps::Act(_), BandSteps::Act(_)) => {
                let mut bands = NonEmpty::new(Band::Mesh24);
                bands.push(Band::Mesh5);
                Extent::Acting(bands)
            }
        }
    }
}

/// Whether a plan acts at all, and on which bands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Extent {
    /// Every band has nothing to do, each for its reason.
    Settled(PerBand<Settled>),
    /// It acts on these bands, in [`Band::VARIANTS`] order.
    Acting(NonEmpty<Band>),
}

impl fmt::Display for Plan {
    /// One line per action, each with its band, in [`Band::VARIANTS`] order; a settled band's
    /// line gives its reason: `mesh5: nothing to do: down (mounting-unset)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (band, steps) in self.without_plans().iter() {
            match steps {
                BandSteps::Settled(settled) => writeln!(f, "{band}: nothing to do: {settled}")?,
                BandSteps::Act(actions) => actions
                    .iter()
                    .try_for_each(|action| writeln!(f, "{band}: {action}"))?,
            }
        }
        Ok(())
    }
}

/// The plan from the whole desired and observed state (ADR-175 item 4), made at `now`. Each band
/// is planned alone (B16).
///
/// # Examples
/// A provisioned `ground` node that radiod has applied nothing to starts both bands, and sets
/// their TX power: the formula's with the default 5 dBi antennas (05 §2.3), 20 − 5 = 15 dBm on
/// `mesh24` and 27 − 5 = 22 dBm on `mesh5`.
///
/// ```
/// use skein_radio_core::testing::{self, GROUND};
/// use skein_radio_core::{Observed, plan};
///
/// let plan = plan(&testing::desired(GROUND), &Observed::at_start(), testing::start());
/// assert_eq!(
///     plan.to_string(),
///     "mesh24: start: not-started\n\
///      mesh24: set-tx-power 15 dBm: started\n\
///      mesh5: start: not-started\n\
///      mesh5: set-tx-power 22 dBm: started\n",
/// );
/// ```
pub fn plan(desired: &Desired, observed: &Observed, now: Instant) -> Plan {
    Plan {
        made_at: now,
        mesh24: band_steps(desired.mesh24(), observed.mesh24()),
        mesh5: band_steps(desired.mesh5(), observed.mesh5()),
    }
}

/// What the plan does to one band, from its verdict alone and what the core knows of it.
fn band_steps<R, W>(
    desired: &BandVerdict<config::Plan<R, W>>,
    observed: &ObservedBand<config::Plan<R, W>>,
) -> BandSteps<config::Plan<R, W>>
where
    R: PartialEq + Clone,
    W: Clone,
{
    match desired {
        BandVerdict::Down(reason) => down_steps(reason, observed),
        BandVerdict::Run(plan) => run_steps(plan, observed),
    }
}

/// A band its verdict keeps down: stopped if radiod started it, or if it has an interface radiod
/// did not record (05 §5.4: "not started or torn down").
fn down_steps<P>(reason: &DownReason, observed: &ObservedBand<P>) -> BandSteps<P> {
    let stop = || {
        BandSteps::Act(NonEmpty::new(BandAction::Stop {
            reason: StopReason::Down(reason.clone()),
        }))
    };
    match observed.applied() {
        Applied::Started { .. } => stop(),
        Applied::Stopped if observed.readings().has_interface() => stop(),
        Applied::Stopped => BandSteps::Settled(Settled::Down(reason.clone())),
    }
}

/// A band that should run with `plan`.
fn run_steps<R, W>(
    plan: &config::Plan<R, W>,
    observed: &ObservedBand<config::Plan<R, W>>,
) -> BandSteps<config::Plan<R, W>>
where
    R: PartialEq + Clone,
    W: Clone,
{
    let readings = *observed.readings();
    let (stop, start, recorded) = match observed.applied() {
        Applied::Stopped if readings.has_interface() => (
            Some(StopReason::Unrecorded),
            Some(StartReason::Unrecorded),
            None,
        ),
        Applied::Stopped => (None, Some(StartReason::NotStarted), None),
        Applied::Started {
            plan: applied,
            tx_power,
        } => match changes(plan, applied) {
            Some(changes) => (
                Some(StopReason::Changed(changes.clone())),
                Some(StartReason::Changed(changes)),
                None,
            ),
            None if readings.link == Reading::Known(MeshLink::NoInterface) => {
                (None, Some(StartReason::InterfaceGone), None)
            }
            None => (None, None, *tx_power),
        },
    };
    let regdomain = plan.link().regdomain();
    let set_regdomain = match readings.regdomain {
        Reading::Known(read) if read != regdomain => {
            Some((regdomain, RegdomainReason::ReadBack(read)))
        }
        Reading::Known(_) | Reading::Unknown => None,
    };
    // No power only where the card's maximum is the formula's one term and is not read (05 §6.2,
    // L5): the driver's default, the channel's maximum, is then the formula's result.
    let set_tx_power = desired_tx_power(plan.tx_ceiling(), readings).and_then(|power| {
        let reason = match &start {
            Some(_) => Some(TxPowerReason::Started),
            None => tx_power_reason(power.level(), readings, recorded),
        };
        reason.map(|reason| (power, reason))
    });
    let start = start.map(|reason| (plan.clone(), reason));
    BandSteps::steps_or_settled(
        in_order(stop, set_regdomain, start, set_tx_power),
        Settled::Runs,
    )
}

/// A band's actions in their order, set here and nowhere else: 05 §5.2's, the stop first, then
/// the regdomain (step 2), the start (step 5) and the TX power (step 6). The Decide row "TX power
/// before the mesh join, 05 §5.2 steps 5–6" (12 §5) may move the TX power before the start; that
/// changes this function alone.
fn in_order<P>(
    stop: Option<StopReason>,
    set_regdomain: Option<(Regdomain, RegdomainReason)>,
    start: Option<(P, StartReason)>,
    set_tx_power: Option<(TxPower, TxPowerReason)>,
) -> Vec<BandAction<P>> {
    let stop = stop.map(|reason| BandAction::Stop { reason });
    let set_regdomain =
        set_regdomain.map(|(regdomain, reason)| BandAction::SetRegdomain { regdomain, reason });
    let start = start.map(|(plan, reason)| BandAction::Start { plan, reason });
    let set_tx_power = set_tx_power.map(|(power, reason)| BandAction::SetTxPower { power, reason });
    [stop, set_regdomain, start, set_tx_power]
        .into_iter()
        .flatten()
        .collect()
}

/// The parts in which `desired` differs from `applied` and that start the band again. The
/// mounting's proof is the same in every plan of a band, and the antenna data, the power request
/// and the TX ceiling only change the TX power.
fn changes<R: PartialEq, W>(
    desired: &config::Plan<R, W>,
    applied: &config::Plan<R, W>,
) -> Option<Changes> {
    Changes::of(|part| match part {
        PlanChange::NodeId => desired.node_id() != applied.node_id(),
        PlanChange::MeshId => desired.mesh().id() != applied.mesh().id(),
        PlanChange::Passphrase => !desired
            .mesh()
            .passphrase()
            .is_same_as(applied.mesh().passphrase()),
        PlanChange::Link => desired.link() != applied.link(),
        PlanChange::Rules => desired.rules() != applied.rules(),
    })
}

/// The formula's TX power (05 §2.3): with the card's maximum where it is read, else without it,
/// which mac80211 caps to the channel's maximum itself.
pub(crate) fn desired_tx_power(ceiling: &TxCeiling, readings: Readings) -> Option<TxPower> {
    match readings.card_max {
        Reading::Known(card_max) => Some(ceiling.with_card_max(card_max)),
        Reading::Unknown => ceiling.without_card_max(),
    }
}

/// Why a running band's TX power is set again to `level`, if it is. A read-back is compared only
/// with the card's maximum read too: without it the formula's level may be one the driver caps,
/// which would never read back as set (ADR-183 item 5). Otherwise radiod's record decides.
fn tx_power_reason(
    level: TxLevel,
    readings: Readings,
    recorded: Option<TxLevel>,
) -> Option<TxPowerReason> {
    match (readings.card_max, readings.tx_power, recorded) {
        (Reading::Known(_), Reading::Known(read), _) => {
            (read != level).then_some(TxPowerReason::ReadBack(read))
        }
        (Reading::Unknown, _, Some(set)) | (Reading::Known(_), Reading::Unknown, Some(set)) => {
            (set != level).then_some(TxPowerReason::Recorded(set))
        }
        (Reading::Unknown, _, None) | (Reading::Known(_), Reading::Unknown, None) => {
            Some(TxPowerReason::NotSet)
        }
    }
}

#[cfg(test)]
mod tests;
