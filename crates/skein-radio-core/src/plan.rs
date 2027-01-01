// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The plan (ADR-175 item 4): from the whole desired and observed state, never from what woke the
//! core, what radiod does to each band, in order, each action with its reason.
//!
//! Each band is planned alone, so a band its verdict keeps down, or whose action fails, takes no
//! other band with it (B16, 05 §5.4); the shell runs each band's actions in order and stops that
//! band's at its first failure. A band's actions come in 05 §5.2's order (ADR-196, ADR-210): stop,
//! the regdomain (step 2), the card's coverage class (04 §4.2), the interface's creation where it
//! does not exist, IPv6 off on it (ADR-180 item 3), the TX power (step 4), start (step 5), and
//! after the join `mesh_nolearn` (04 §4.2), which the kernel refuses before it. The TX power is
//! set on the interface before every start, so a band never joins at the driver's default power,
//! which can exceed its EIRP limit, and it is read back only after the join, as mac80211 reports
//! no level before it (ADR-193, A12). IPv6 is turned off on every new interface, and on one the
//! band starts on that is not read with it off; the start takes the proof that it is read off
//! ([`Ipv6Off`], ADR-180 item 9), so it comes a trigger after the write, never in
//! its plan, and the interface never comes up with IPv6. No interface is created under a
//! `wpa_supplicant@` unit that may run, which would bring it up and join first: the unit is
//! stopped before unless it is read stopped, `inactive` or `failed` (ADR-196 item 4). Nor is one
//! created while the band's link is unread, which says nothing of whether it exists, nor are
//! `ipv6-off`, the TX power, a start or `mesh_nolearn` planned: they wait for the reading (ADR-217
//! item 1). A stop that is due and the card's settings come all the same, and with nothing else to
//! do the band's reason is `link-unread` (ADR-225 items 1 and 2). A running band whose formula
//! level falls below the level in force is stopped while its link is unread, as the lower level
//! cannot be set on its interface (ADR-225 item 3). One function, `in_order`, sets that order. A
//! failed TX power leaves its band unstarted: the shell runs none of a band's actions after one
//! that fails.
//!
//! What a band's plan compares (ADR-115's follow-up): the desired plan with the one radiod started
//! the band with, part by part ([`PlanChange`]), the passphrase by skein-passphrase's
//! `Passphrase::is_same_as`, as no read-back shows it and plans have no `Eq`. A change of any part
//! starts the band again; the antenna data and the power request only change the TX power
//! (05 §5.3). Readings are compared exactly (ADR-183 item 5).

use std::fmt;
use std::time::Instant;

use skein_common::error::is_kind;
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{
    Band, CoverageClass, DistanceTooLong, IfIndex, PerBand, Regdomain, TxLevel,
};
use skein_config::tx_power::{TxCeiling, TxPower};
use skein_config::{
    self as config, BandRules, BandVerdict, DownReason, LinkProfile, Mesh5Plan, Mesh24Plan,
};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};

use crate::desired::Desired;
use crate::observed::{
    Applied, Coverage, Ipv6, Ipv6Off, Joined, KnownLevel, LevelUnknown, MayRun, MeshLink,
    MeshNolearn, Observed, ObservedBand, Reading, Readings, StartedLevel,
};
use crate::ran::{BandResult, NoSuchAction, Ran};

mod reason;

pub use reason::{
    Changes, CoverageClassReason, CoverageClassReasonKind, CreateInterfaceReason,
    CreateInterfaceReasonKind, Ipv6OffReason, Ipv6OffReasonKind, MeshNolearnReason,
    MeshNolearnReasonKind, PlanChange, RegdomainReason, RegdomainReasonKind, Settled, SettledKind,
    StartReason, StartReasonKind, StopReason, StopReasonKind, TxLevelDrop, TxPowerReason,
    TxPowerReasonKind,
};

/// One action on a band, with its reason. `P` is the band's plan: [`Mesh24Plan`] or [`Mesh5Plan`],
/// which only the validator builds, so a start carries its proofs (`Mesh5Plan` the `ground`
/// mounting's); `()` where the plan is left out, as in the status.
///
/// The variants, and so [`BandActionKind::VARIANTS`], are in the order the shell runs a band's
/// actions, the one `in_order` sets (05 §5.2): a band has one action of each kind at most, in
/// that order.
///
/// Only the planner builds one: each variant is `#[non_exhaustive]`, so code outside the crate
/// reads an action and cannot write one, such as a TX power the formula did not give the band:
///
/// ```compile_fail,E0639
/// use skein_common::radio::IfIndex;
/// use skein_radio_core::{BandAction, TxPowerReason};
/// use skein_config::tx_power::TxPower;
///
/// fn forge(power: TxPower, interface: IfIndex) -> BandAction<()> {
///     BandAction::SetTxPower { power, interface, reason: TxPowerReason::NotSet }
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(BandActionKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`BandAction`]. The text form is its label."
)]
pub enum BandAction<P> {
    /// Tear the band down: its mesh, its `wpa_supplicant` and its interface (05 §5.3, §5.4).
    /// The shell's contract (S3.01m): a stop succeeds when the unit is already inactive or failed
    /// and the interface already gone, as one that failed would keep a band from recovering
    /// (after a driver reload its unit may run while its interface is gone, ADR-196 item 4).
    #[strum_discriminants(strum(to_string = "stop"))]
    #[non_exhaustive]
    Stop {
        /// Why.
        reason: StopReason,
    },
    /// Set the regdomain (05 §5.2 step 2). Most drivers share cfg80211's country between their
    /// bands; each band that needs it lists it, so its actions stand alone (B16), and setting it
    /// again changes nothing.
    #[strum_discriminants(strum(to_string = "set-regdomain"))]
    #[non_exhaustive]
    SetRegdomain {
        /// The profile's regdomain.
        regdomain: Regdomain,
        /// Why.
        reason: RegdomainReason,
    },
    /// Set the card's coverage class to the node's (04 §4.2, ADR-063, ADR-210): one value for the
    /// card, for the longer of the two bands' distances, so each band that needs it lists it, as
    /// the regdomain, and setting it again changes nothing. Never planned where the card has none
    /// ([`Coverage::Unsupported`]).
    #[strum_discriminants(strum(to_string = "set-coverage-class"))]
    #[non_exhaustive]
    SetCoverageClass {
        /// The node's class.
        class: CoverageClass,
        /// Why.
        reason: CoverageClassReason,
    },
    /// Create the band's mesh interface, with its MAC address on its wiphy, for every card
    /// (ADR-196): before its TX power, so the level is set on an interface that exists, whichever
    /// path the card's quirk module takes (ADR-193 item 3).
    #[strum_discriminants(strum(to_string = "create-interface"))]
    #[non_exhaustive]
    CreateInterface {
        /// Why.
        reason: CreateInterfaceReason,
    },
    /// Turn IPv6 off on the band's interface, its `disable_ipv6` sysctl (ADR-180 item 3, ADR-210):
    /// before the band starts, so the interface never comes up with it, and whenever it is read
    /// on.
    #[strum_discriminants(strum(to_string = "ipv6-off"))]
    #[non_exhaustive]
    Ipv6Off {
        /// Why.
        reason: Ipv6OffReason,
    },
    /// Set the band's TX power to the formula's level (05 §2.3, §5.2 step 4), before the band
    /// starts (ADR-193), or on a band that runs. The shell's contract (ADR-226): it sets the level
    /// on `interface` alone (through its wiphy on ADR-193 item 3's per-wiphy path), and keys the
    /// bound it keeps of the level by that index.
    #[strum_discriminants(strum(to_string = "set-tx-power"))]
    #[non_exhaustive]
    SetTxPower {
        /// The formula's result: the level to set, the term that limits it, the estimated EIRP.
        power: TxPower,
        /// The band's interface, as its link reading names it: the one a start after the set
        /// takes the proof of IPv6 off on, or the one the band runs on.
        interface: IfIndex,
        /// Why.
        reason: TxPowerReason,
    },
    /// Start the band with this plan on its interface: its `wpa_supplicant` unit, which brings the
    /// interface up and joins the mesh (05 §5.2 step 5, ADR-196). It takes the proof that IPv6 was
    /// read off on that interface (ADR-180 item 9), so it never shares a plan with the `ipv6-off`
    /// that made it so. `mesh5`'s CAC and the proof it gives come with S3.06. The shell's
    /// contracts (S3.01m): it starts the band only on the interface the proof names, and a
    /// `unit-stopped` start of a unit that hit its `StartLimitBurst` needs the shell's
    /// `ResetFailedUnit` first, or systemd refuses it.
    #[strum_discriminants(strum(to_string = "start"))]
    #[non_exhaustive]
    Start {
        /// The validator's plan.
        plan: P,
        /// The proof that IPv6 is off on the band's interface.
        ipv6_off: Ipv6Off,
        /// Why.
        reason: StartReason,
    },
    /// Set the band's `mesh_nolearn` (04 §4.2, ADR-063, ADR-210): after the join, as the kernel
    /// refuses it before (`ENOLINK`), so only on a band that runs, never in a plan that starts it.
    #[strum_discriminants(strum(to_string = "set-mesh-nolearn"))]
    #[non_exhaustive]
    SetMeshNolearn {
        /// Why.
        reason: MeshNolearnReason,
    },
}

impl TextForm for BandActionKind {
    const WHAT: &'static str = "band action";
}

const _: () = is_kind::<BandActionKind>();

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
            Self::Stop { reason } => BandAction::Stop {
                reason: reason.clone(),
            },
            Self::SetRegdomain { regdomain, reason } => BandAction::SetRegdomain {
                regdomain: *regdomain,
                reason: *reason,
            },
            Self::SetCoverageClass { class, reason } => BandAction::SetCoverageClass {
                class: *class,
                reason: *reason,
            },
            Self::CreateInterface { reason } => BandAction::CreateInterface { reason: *reason },
            Self::Ipv6Off { reason } => BandAction::Ipv6Off { reason: *reason },
            Self::SetTxPower {
                power,
                interface,
                reason,
            } => BandAction::SetTxPower {
                power: *power,
                interface: *interface,
                reason: *reason,
            },
            Self::Start {
                plan: _,
                ipv6_off,
                reason,
            } => BandAction::Start {
                plan: (),
                ipv6_off: *ipv6_off,
                reason: *reason,
            },
            Self::SetMeshNolearn { reason } => BandAction::SetMeshNolearn { reason: *reason },
        }
    }
}

impl<P> fmt::Display for BandAction<P> {
    /// Its label, what it sets, and why: `set-tx-power 13 dBm: recorded-differs (15 dBm)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::Stop { reason } => write!(f, "{kind}: {reason}"),
            Self::SetRegdomain { regdomain, reason } => write!(f, "{kind} {regdomain}: {reason}"),
            Self::SetCoverageClass { class, reason } => write!(f, "{kind} {class}: {reason}"),
            Self::CreateInterface { reason } => write!(f, "{kind}: {reason}"),
            Self::Ipv6Off { reason } => write!(f, "{kind}: {reason}"),
            Self::SetTxPower {
                power,
                interface: _,
                reason,
            } => write!(f, "{kind} {}: {reason}", power.level()),
            Self::Start {
                plan: _,
                ipv6_off: _,
                reason,
            } => write!(f, "{kind}: {reason}"),
            Self::SetMeshNolearn { reason } => write!(f, "{kind}: {reason}"),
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

    /// The actions, in order: what a run reports done of them.
    pub(crate) fn into_actions(self) -> Vec<BandAction<P>> {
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
///
/// The shell runs each band's actions by reference and reports how they went with
/// [`Plan::ran`], which consumes the plan: a [`Ran`] is built from the plan that ran and no other,
/// and as a plan is not `Clone`, one plan gives one report.
#[must_use = "a plan does nothing until the shell runs it"]
#[derive(Debug)]
pub struct Plan {
    mesh24: BandSteps<Mesh24Plan>,
    mesh5: BandSteps<Mesh5Plan>,
}

impl Plan {
    /// What it does to `mesh24`.
    pub const fn mesh24(&self) -> &BandSteps<Mesh24Plan> {
        &self.mesh24
    }

    /// What it does to `mesh5`.
    pub const fn mesh5(&self) -> &BandSteps<Mesh5Plan> {
        &self.mesh5
    }

    /// Each band's steps without the plans: what the status shows of them.
    pub fn without_plans(&self) -> PerBand<BandSteps<()>> {
        PerBand::new(self.mesh24.without_plan(), self.mesh5.without_plan())
    }

    /// How the shell's run of this plan went: each band's [`BandResult`], and what the shell read
    /// of each band after the run. The actions a band reports done are those before the one that
    /// failed, all of them if none did, so a failed action is never recorded as done.
    ///
    /// # Errors
    /// [`NoSuchAction`] if a band reports a failure of an action its steps do not have: a fault of
    /// the shell's, which the core never records.
    pub fn ran(
        self,
        mesh24: BandResult,
        mesh5: BandResult,
        readings: PerBand<Readings>,
    ) -> Result<Ran, NoSuchAction> {
        Ran::of(self.mesh24, mesh24, self.mesh5, mesh5, readings)
    }

    /// Whether it acts at all, and on which bands.
    pub(crate) fn extent(&self) -> Extent {
        match (&self.mesh24, &self.mesh5) {
            (BandSteps::Settled(mesh24), BandSteps::Settled(mesh5)) => {
                Extent::Settled(PerBand::new(mesh24.clone(), mesh5.clone()))
            }
            (BandSteps::Act(_), BandSteps::Settled(_)) => Extent::Acting(Bands::Mesh24),
            (BandSteps::Settled(_), BandSteps::Act(_)) => Extent::Acting(Bands::Mesh5),
            (BandSteps::Act(_), BandSteps::Act(_)) => Extent::Acting(Bands::Both),
        }
    }
}

/// One band or both: the bands a plan acts on, or that a run leaves something to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bands {
    /// `mesh24` alone.
    Mesh24,
    /// `mesh5` alone.
    Mesh5,
    /// `mesh24` and `mesh5`.
    Both,
}

/// Whether a plan acts at all, and on which bands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Extent {
    /// Every band has nothing to do, each for its reason.
    Settled(PerBand<Settled>),
    /// It acts on these bands.
    Acting(Bands),
}

impl fmt::Display for Plan {
    /// One line per action, each with its band, in
    /// [`Band::VARIANTS`](skein_common::radio::Band::VARIANTS) order; a settled band's line
    /// gives its reason: `mesh5: nothing to do: down (mounting-unset)`.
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

/// The plan from the whole desired and observed state (ADR-175 item 4), at `now`, which no
/// decision reads before DFS (S3.06). Each band is planned alone (B16).
///
/// # Examples
/// A provisioned `ground` node that radiod has applied nothing to, and of which the shell read each
/// band's link with no interface, and nothing else, stops each band's unit, which may run (ADR-196
/// item 4), creates its interface and turns IPv6 off on it (ADR-180 item 3, ADR-210). Its TX power
/// and its start come a trigger later, once IPv6 is read off on the interface (item 9, ADR-193);
/// its cards' coverage class is unread, so it is not set. With its links unread too, it stops each
/// unit all the same, and its interfaces wait for the readings (ADR-217).
///
/// ```
/// use skein_radio_core::testing::{self, GROUND};
/// use skein_radio_core::{Observed, plan};
///
/// let desired = testing::desired(GROUND);
/// let plan_of = |observed: &Observed| plan(&desired, observed, testing::start()).to_string();
/// assert_eq!(
///     plan_of(&testing::read_at_start(testing::fresh())),
///     "mesh24: stop: unit-may-run (unread)\n\
///      mesh24: create-interface: not-present\n\
///      mesh24: ipv6-off: new-interface\n\
///      mesh5: stop: unit-may-run (unread)\n\
///      mesh5: create-interface: not-present\n\
///      mesh5: ipv6-off: new-interface\n",
/// );
/// assert_eq!(
///     plan_of(&Observed::at_start()),
///     "mesh24: stop: unit-may-run (unread)\n\
///      mesh5: stop: unit-may-run (unread)\n",
/// );
/// ```
pub fn plan(desired: &Desired, observed: &Observed, _now: Instant) -> Plan {
    Plan {
        mesh24: band_steps(desired.mesh24(), observed.mesh24()),
        mesh5: band_steps(desired.mesh5(), observed.mesh5()),
    }
}

/// What the plan does to one band, from its verdict alone and what the core knows of it.
fn band_steps<R: BandRules>(
    desired: &BandVerdict<config::Plan<R>>,
    observed: &ObservedBand<config::Plan<R>>,
) -> BandSteps<config::Plan<R>> {
    match desired {
        BandVerdict::Down(reason) => down_steps(reason, observed),
        BandVerdict::Run(plan) => run_steps(plan, observed),
    }
}

/// A band its verdict keeps down: stopped if radiod started it or created its interface
/// (`InterfaceCreated`), if it has an interface radiod did not record, or if its unit may run its
/// supplicant, read running or unread (05 §5.4: "not started or torn down"; ADR-196 item 5): a
/// unit outlives radiod's restarts, so a band whose verdict turned down while radiod was down may
/// still run. An unread unit is stopped at every trigger until it is read. A failed unit runs
/// nothing, and a stop would leave it failed, so the plan would never settle.
fn down_steps<P>(reason: &DownReason, observed: &ObservedBand<P>) -> BandSteps<P> {
    let stop = || {
        BandSteps::Act(NonEmpty::new(BandAction::Stop {
            reason: StopReason::Down(reason.clone()),
        }))
    };
    match observed.applied() {
        Applied::Started { .. } | Applied::InterfaceCreated { .. } => stop(),
        Applied::Stopped if observed.readings().has_interface() => stop(),
        Applied::Stopped if !observed.readings().unit_is_stopped() => stop(),
        Applied::Stopped => BandSteps::Settled(Settled::Down(reason.clone())),
    }
}

/// What a band that should run needs of its lifecycle, from radiod's record and the readings.
enum Lifecycle {
    /// Give it a new interface with IPv6 off, after a stop where it may run: a stop ends its unit
    /// and removes its interface. It starts a trigger later, once IPv6 is read off on the new
    /// interface (ADR-180 item 9).
    NewInterface {
        /// Why it stops first, if it does.
        stop: Option<StopReason>,
        /// Why its new interface is created.
        create: CreateInterfaceReason,
    },
    /// Start it on its interface, the one radiod created or the one its supplicant ended on, once
    /// IPv6 is read off on it; until then, turn IPv6 off.
    Start {
        /// Why it starts.
        start: StartReason,
    },
    /// It runs with the desired plan.
    Runs {
        /// What radiod knows of the TX power it set since it started or adopted the band.
        recorded: StartedLevel,
        /// Its interface, as its link reads it.
        interface: Interface,
    },
    /// Its link is unread, so the core cannot tell whether its interface exists (ADR-217): no
    /// interface is created, and none of the actions on the interface after a creation comes,
    /// until the link is read. A stop needs no reading of the link, so a stop that is due comes
    /// (ADR-225 item 2), and a lower TX power is one (item 3).
    LinkUnread {
        /// Why it stops, if it does.
        stop: Option<StopReason>,
    },
}

/// The interface of a band that runs, as its link reads it: a link with no interface is none, as
/// the band gets a new one ([`CreateInterfaceReason::Gone`]).
#[derive(Debug, Clone, Copy)]
enum Interface {
    /// It has not joined yet: this interface.
    NotJoined(IfIndex),
    /// It has joined, with the TX power and `mesh_nolearn` read of it.
    Joined(Joined),
}

impl Interface {
    /// Its index: the one a TX power set names (ADR-226).
    const fn index(self) -> IfIndex {
        match self {
            Self::NotJoined(interface) | Self::Joined(Joined { interface, .. }) => interface,
        }
    }
}

/// A band that should run with `plan`; while its link is unread, it creates no interface and acts
/// on none (ADR-217, ADR-225).
fn run_steps<R: BandRules>(
    plan: &config::Plan<R>,
    observed: &ObservedBand<config::Plan<R>>,
) -> BandSteps<config::Plan<R>> {
    let readings = *observed.readings();
    // No power only where the card's maximum is the formula's one term and is not read (05 §6.2,
    // L5): the driver's default, the channel's maximum, is then the formula's result.
    let power = desired_tx_power(plan.tx_ceiling(), readings.card_max);
    let lifecycle = match readings.link {
        Reading::Known(link) => lifecycle(plan, observed.applied(), link, readings),
        // ADR-217: unread is unknown, not absent, and a creation over an interface that exists
        // fails at every trigger (ADR-189).
        Reading::Unknown => Lifecycle::LinkUnread {
            stop: stop_while_link_unread(
                plan,
                observed.applied(),
                readings.unit_may_run(),
                readings.card_max,
            ),
        },
    };
    let regdomain = plan.link().regdomain();
    let set_regdomain = match readings.regdomain {
        Reading::Known(read) if read != regdomain => {
            Some((regdomain, RegdomainReason::ReadBack(read)))
        }
        Reading::Known(_) | Reading::Unknown => None,
    };
    let set_coverage_class = coverage_class_to_set(plan.link(), readings.coverage);
    let ipv6_off = ipv6_off_reason(&lifecycle, readings.ipv6_of_interface());
    // The start and the TX power before it wait for the proof that IPv6 is off (ADR-180 item 9).
    let proof = match &lifecycle {
        Lifecycle::Start { .. } => readings.ipv6_off(),
        Lifecycle::NewInterface { .. } | Lifecycle::Runs { .. } | Lifecycle::LinkUnread { .. } => {
            None
        }
    };
    let set_tx_power = power.and_then(|power| {
        let (interface, reason) = match &lifecycle {
            Lifecycle::NewInterface { .. } | Lifecycle::LinkUnread { .. } => None,
            Lifecycle::Start { .. } => {
                proof.map(|proof| (proof.interface(), TxPowerReason::BeforeStart))
            }
            Lifecycle::Runs {
                recorded,
                interface,
            } => tx_power_reason(power.level(), readings.card_max, *interface, *recorded)
                .map(|reason| (interface.index(), reason)),
        }?;
        Some((power, interface, reason))
    });
    // The kernel refuses `mesh_nolearn` before the join, so a plan that starts the band never sets
    // it: the observe after the join does.
    let set_mesh_nolearn = match &lifecycle {
        Lifecycle::Runs { interface, .. } => mesh_nolearn_reason(*interface),
        Lifecycle::NewInterface { .. } | Lifecycle::Start { .. } | Lifecycle::LinkUnread { .. } => {
            None
        }
    };
    // A band whose link is unread that is left nothing to do waits for the reading (ADR-225 item
    // 1), a running one included: with the link unread, the readings cannot show that it runs.
    let settled = match lifecycle {
        Lifecycle::LinkUnread { .. } => Settled::LinkUnread,
        Lifecycle::NewInterface { .. } | Lifecycle::Start { .. } | Lifecycle::Runs { .. } => {
            Settled::Runs
        }
    };
    let (stop, create_interface, start) = match lifecycle {
        Lifecycle::NewInterface { stop, create } => (stop, Some(create), None),
        Lifecycle::Start { start } => (None, None, proof.map(|proof| (proof, start))),
        Lifecycle::Runs { .. } => (None, None, None),
        Lifecycle::LinkUnread { stop } => (stop, None, None),
    };
    let start = start.map(|(proof, reason)| (plan.clone(), proof, reason));
    BandSteps::steps_or_settled(
        in_order(
            stop,
            set_regdomain,
            set_coverage_class,
            create_interface,
            ipv6_off,
            set_tx_power,
            start,
            set_mesh_nolearn,
        ),
        settled,
    )
}

/// What a band that should run with `plan` needs of its lifecycle, from radiod's record `applied`
/// and the readings, its link read as `link`.
fn lifecycle<R: BandRules>(
    plan: &config::Plan<R>,
    applied: &Applied<config::Plan<R>>,
    link: MeshLink,
    readings: Readings,
) -> Lifecycle {
    let interface_gone = link == MeshLink::NoInterface;
    // ADR-196 item 4: no interface is created under a unit that may run a supplicant, whatever
    // the record says. Its unit survives a driver reload and radiod's restarts, and would bring
    // the new interface up and join at the driver's default power before its TX power is set.
    let on_new_interface = |create| Lifecycle::NewInterface {
        stop: readings.unit_may_run().map(StopReason::UnitMayRun),
        create,
    };
    match applied {
        Applied::Stopped => match link {
            MeshLink::NoInterface => on_new_interface(CreateInterfaceReason::NotPresent),
            MeshLink::NotJoined(_) | MeshLink::Joined(_) => Lifecycle::NewInterface {
                stop: Some(StopReason::Unrecorded),
                create: CreateInterfaceReason::AfterStop,
            },
        },
        Applied::InterfaceCreated { .. } if interface_gone => {
            on_new_interface(CreateInterfaceReason::Gone)
        }
        Applied::InterfaceCreated { .. } => Lifecycle::Start {
            start: StartReason::NotStarted,
        },
        Applied::Started {
            plan: applied,
            tx_power,
        } => match changes(plan, applied) {
            Some(changes) => Lifecycle::NewInterface {
                stop: Some(StopReason::Changed(changes)),
                create: CreateInterfaceReason::AfterStop,
            },
            None => match link {
                MeshLink::NoInterface => on_new_interface(CreateInterfaceReason::Gone),
                // Its supplicant ended: started again on its interface, its TX power first; the
                // next trigger retries a start that fails, with no backoff (ADR-189).
                MeshLink::NotJoined(_) | MeshLink::Joined(_) if readings.unit_is_stopped() => {
                    Lifecycle::Start {
                        start: StartReason::UnitStopped,
                    }
                }
                MeshLink::NotJoined(interface) => Lifecycle::Runs {
                    recorded: *tx_power,
                    interface: Interface::NotJoined(interface),
                },
                MeshLink::Joined(joined) => Lifecycle::Runs {
                    recorded: *tx_power,
                    interface: Interface::Joined(joined),
                },
            },
        },
    }
}

/// The stop a band that should run with `plan`, its link unread, is due, if it is: an unread link
/// holds back no stop, which needs no reading of it (ADR-225 item 2). A band radiod has no record
/// of may need a new interface, so its unit is stopped where it may run (`may_run`, ADR-196 item
/// 4); a band that runs with another plan is stopped for it. One with an interface, radiod's own
/// or one that runs with the desired plan, is stopped where its unit may run and the formula's
/// level, with the card's maximum `card_max`, is below the level radiod knows to be in force:
/// the level cannot be set on an interface that is not read, and the stop goes through the unit
/// (owner decision of 2027-01-01, ADR-225 item 3).
fn stop_while_link_unread<R: BandRules>(
    plan: &config::Plan<R>,
    applied: &Applied<config::Plan<R>>,
    may_run: Option<MayRun>,
    card_max: Reading<TxLevel>,
) -> Option<StopReason> {
    let lowered = || {
        may_run.and_then(|_| match level_in_force(applied, card_max)? {
            InForce::Level(in_force) => TxLevelDrop::new(in_force, formula_level(plan, card_max)?)
                .map(StopReason::TxPowerLowered),
            InForce::Unknown(why) => Some(StopReason::TxPowerUnknown(why)),
        })
    };
    match applied {
        Applied::Stopped => may_run.map(StopReason::UnitMayRun),
        Applied::InterfaceCreated { .. } => lowered(),
        Applied::Started {
            plan: started,
            tx_power: _,
        } => changes(plan, started)
            .map(StopReason::Changed)
            .or_else(lowered),
    }
}

/// The TX power level in force on a band, as far as radiod knows it (ADR-225 item 3, ADR-226).
#[derive(Debug, Clone, Copy)]
enum InForce {
    /// This level, exact or an upper bound.
    Level(TxLevel),
    /// It cannot know it (ADR-226 item 6).
    Unknown(LevelUnknown),
}

/// The TX power level in force on a band as far as radiod knows it (ADR-225 item 3): the one it
/// set last on the band's interface, before a start that did not report done too, or an upper
/// bound its shell kept, which an adoption records (ADR-226), or one of a set that did not report
/// done (ADR-227); or, on a band the shell adopted while handing no levels (ADR-191 item 1), or one
/// started at the driver's default (L5), the formula's level of its plan, at the card's maximum
/// `card_max`. Unknown on a band adopted while the shell keeps levels and none bounds its
/// interface (ADR-226 item 6), or after a set on its estimated level did not report done
/// (ADR-227).
fn level_in_force<R: BandRules>(
    applied: &Applied<config::Plan<R>>,
    card_max: Reading<TxLevel>,
) -> Option<InForce> {
    match applied {
        Applied::Stopped => None,
        Applied::InterfaceCreated { tx_power } => {
            tx_power.map(|known| InForce::Level(known.ceiling()))
        }
        Applied::Started { plan, tx_power } => match *tx_power {
            StartedLevel::Known(known) => Some(InForce::Level(known.ceiling())),
            StartedLevel::Estimated => formula_level(plan, card_max).map(InForce::Level),
            StartedLevel::Unknown(why) => Some(InForce::Unknown(why)),
        },
    }
}

/// The formula's level for `plan` with the card's maximum `card_max` (05 §2.3).
fn formula_level<R: BandRules>(
    plan: &config::Plan<R>,
    card_max: Reading<TxLevel>,
) -> Option<TxLevel> {
    desired_tx_power(plan.tx_ceiling(), card_max).map(|power| power.level())
}

/// The node's coverage class (04 §4.2, ADR-063): one value for the card, for the longer of the
/// profile's two band distances whichever bands run, as `iw phy set distance` computes it
/// (ADR-210).
fn node_coverage_class(link: &LinkProfile) -> Result<CoverageClass, DistanceTooLong> {
    let settings = link.settings();
    let longest = settings
        .distance_m(Band::Mesh24)
        .max(settings.distance_m(Band::Mesh5));
    CoverageClass::for_distance(longest.get())
}

/// The coverage class a band's card is set, and why, if it is (04 §4.2, ADR-210): the node's,
/// where the card reads another. Like the regdomain, an unread class is not set. Nor is one the
/// card's quirk module rules out, its reason in the readings (ADR-210 item 2, ADR-211): a card
/// without one ([`Coverage::Unsupported`], `mac80211_hwsim`), whose refusal would fail the band's
/// actions at every trigger, and one it reads [`Coverage::Unverified`] (mt7996e). A distance past
/// class 255, which iw refuses too, is set none either; A18 refuses it at build time (05 §4), so
/// no profile the node trusts has one (ADR-076).
fn coverage_class_to_set(
    link: &LinkProfile,
    coverage: Reading<Coverage>,
) -> Option<(CoverageClass, CoverageClassReason)> {
    match (node_coverage_class(link), coverage) {
        (Ok(class), Reading::Known(Coverage::Class(read))) if read != class => {
            Some((class, CoverageClassReason::ReadBack(read)))
        }
        (
            Ok(_),
            Reading::Known(Coverage::Class(_) | Coverage::Unsupported | Coverage::Unverified)
            | Reading::Unknown,
        )
        // Unreachable for a profile the node trusts (ADR-076): A18 refuses it at build time.
        | (Err(_), Reading::Known(_) | Reading::Unknown) => None,
    }
}

/// Why IPv6 is turned off on a band's interface, if it is (ADR-180 items 3 and 9, ADR-210): on
/// every new interface, and on one the band starts on that is not read with IPv6 off, so the
/// interface never comes up with it: the start waits for the reading. On a band that runs,
/// whenever it is read on (a move into another network namespace turns it on again). `ipv6` is
/// the reading of the interface the band has now ([`Readings::ipv6_of_interface`]): one of
/// another index is no reading of it.
const fn ipv6_off_reason(lifecycle: &Lifecycle, ipv6: Reading<Ipv6>) -> Option<Ipv6OffReason> {
    match lifecycle {
        Lifecycle::NewInterface { .. } => Some(Ipv6OffReason::NewInterface),
        Lifecycle::Start { .. } => match ipv6 {
            Reading::Known(Ipv6::Off(_)) => None,
            Reading::Known(Ipv6::On(_)) => Some(Ipv6OffReason::ReadOn),
            Reading::Unknown => Some(Ipv6OffReason::Unread),
        },
        Lifecycle::Runs { .. } => match ipv6 {
            Reading::Known(Ipv6::On(_)) => Some(Ipv6OffReason::ReadOn),
            Reading::Known(Ipv6::Off(_)) | Reading::Unknown => None,
        },
        Lifecycle::LinkUnread { .. } => None,
    }
}

/// Why a running band's `mesh_nolearn` is set, if it is (04 §4.2, ADR-210): from its read-back,
/// which only a joined `interface` holds.
const fn mesh_nolearn_reason(interface: Interface) -> Option<MeshNolearnReason> {
    match interface {
        Interface::Joined(Joined {
            nolearn: Reading::Known(MeshNolearn::Off),
            ..
        }) => Some(MeshNolearnReason::ReadOff),
        Interface::Joined(Joined {
            nolearn: Reading::Known(MeshNolearn::On) | Reading::Unknown,
            ..
        })
        | Interface::NotJoined(_) => None,
    }
}

/// A band's actions in their order, set here and nowhere else (ADR-196, ADR-210): 05 §5.2's, the
/// stop first, then the regdomain (step 2) and the card's coverage class (04 §4.2), both the
/// wiphy's, the interface's creation and IPv6 off on it (ADR-180 item 3), the TX power (step 4),
/// the start (step 5), and `mesh_nolearn`, which needs the join. So the band joins at the
/// formula's level, set on an interface that exists and never came up with IPv6 (ADR-193); a
/// start and the `ipv6-off` before it are never in one plan (ADR-180 item 9). One
/// start runs with no TX power before it: where the formula's only term is the card's maximum and
/// it is unread (05 §6.2, L5), the driver's channel maximum is the formula's result; no shipped
/// profile reaches it. A band has one action of each kind at most, so a run's report names the
/// one that failed by its kind ([`BandResult::Failed`]). [`BandAction`]'s variants are in this
/// order, and a test pins [`BandActionKind::VARIANTS`] to it.
#[expect(
    clippy::too_many_arguments,
    reason = "one argument per kind of action, in their run order, which is the point"
)]
fn in_order<P>(
    stop: Option<StopReason>,
    set_regdomain: Option<(Regdomain, RegdomainReason)>,
    set_coverage_class: Option<(CoverageClass, CoverageClassReason)>,
    create_interface: Option<CreateInterfaceReason>,
    ipv6_off: Option<Ipv6OffReason>,
    set_tx_power: Option<(TxPower, IfIndex, TxPowerReason)>,
    start: Option<(P, Ipv6Off, StartReason)>,
    set_mesh_nolearn: Option<MeshNolearnReason>,
) -> Vec<BandAction<P>> {
    let stop = stop.map(|reason| BandAction::Stop { reason });
    let set_regdomain =
        set_regdomain.map(|(regdomain, reason)| BandAction::SetRegdomain { regdomain, reason });
    let set_coverage_class =
        set_coverage_class.map(|(class, reason)| BandAction::SetCoverageClass { class, reason });
    let create_interface = create_interface.map(|reason| BandAction::CreateInterface { reason });
    let ipv6_off = ipv6_off.map(|reason| BandAction::Ipv6Off { reason });
    let set_tx_power = set_tx_power.map(|(power, interface, reason)| BandAction::SetTxPower {
        power,
        interface,
        reason,
    });
    let start = start.map(|(plan, ipv6_off, reason)| BandAction::Start {
        plan,
        ipv6_off,
        reason,
    });
    let set_mesh_nolearn = set_mesh_nolearn.map(|reason| BandAction::SetMeshNolearn { reason });
    [
        stop,
        set_regdomain,
        set_coverage_class,
        create_interface,
        ipv6_off,
        set_tx_power,
        start,
        set_mesh_nolearn,
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The parts in which `desired` differs from `applied` and that start the band again. The
/// mounting's proof is the same in every plan of a band, and the antenna data, the power request
/// and the TX ceiling only change the TX power.
fn changes<R: BandRules>(desired: &config::Plan<R>, applied: &config::Plan<R>) -> Option<Changes> {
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
pub(crate) fn desired_tx_power(ceiling: &TxCeiling, card_max: Reading<TxLevel>) -> Option<TxPower> {
    match card_max {
        Reading::Known(card_max) => Some(ceiling.with_card_max(card_max)),
        Reading::Unknown => ceiling.without_card_max(),
    }
}

/// Why a running band's TX power is set again to `level`, if it is. A read-back is compared only
/// after the join, as mac80211 reports no level before it (ADR-193 item 1, A12): only a joined
/// `interface` holds one, and one not joined yet changes nothing; and only with the card's maximum,
/// `card_max`, read too, as without it the formula's level may be one the driver caps, which would
/// never read back as set (ADR-183 item 5). Otherwise radiod's record decides.
fn tx_power_reason(
    level: TxLevel,
    card_max: Reading<TxLevel>,
    interface: Interface,
    recorded: StartedLevel,
) -> Option<TxPowerReason> {
    let read_back = match (card_max, interface) {
        (
            Reading::Known(_),
            Interface::Joined(Joined {
                tx_power: Reading::Known(read),
                ..
            }),
        ) => Some(read),
        (Reading::Known(_) | Reading::Unknown, Interface::Joined(_) | Interface::NotJoined(_)) => {
            None
        }
    };
    match (read_back, recorded) {
        (Some(read), _) if read != level => Some(TxPowerReason::ReadBack(read)),
        (Some(_), StartedLevel::Known(KnownLevel::Set(_))) => None,
        (None, StartedLevel::Known(KnownLevel::Set(set))) => {
            (set != level).then_some(TxPowerReason::Recorded(set))
        }
        // A bound, an estimate or no knowledge is no level set: the formula's is set once, read
        // back at it or not, so the record becomes exact and a later unread link stops the band
        // for no unknown or higher level (owner decision of 2027-01-01, ADR-226 item 4).
        (
            Some(_) | None,
            StartedLevel::Known(KnownLevel::AtMost(_))
            | StartedLevel::Estimated
            | StartedLevel::Unknown(_),
        ) => Some(TxPowerReason::NotSet),
    }
}

#[cfg(test)]
mod tests;
