// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Why the plan does what it does to a band (AGENTS.md *Decisions return outcomes with reasons*):
//! one reason enum per action, and one for a band with nothing to do. Each has a `kind()`, whose
//! text form is a stable, low-cardinality label for logs, status and metrics. No reason holds a
//! secret: a changed passphrase is named by [`PlanChange::Passphrase`], which holds nothing.

use std::fmt;

use skein_common::error::is_kind;
use skein_common::name::{TextForm, UnknownName};
use skein_common::non_empty::NonEmpty;
use skein_common::radio::{CoverageClass, Regdomain, TxLevel};
use skein_config::DownReason;
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};

use crate::observed::{LevelUnknown, MayRun};

/// A part of a band's plan whose change makes the band start again (05 §5.3: a mounting change
/// never does on `mesh24`, as its plan does not hold the mounting). The antenna data and the power
/// request are not among them: they only change the TX power. The text form names the part.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlanChange {
    /// The node ID, and with it the band's MAC (04 §9).
    #[strum(to_string = "node-id")]
    NodeId,
    /// The mesh ID.
    #[strum(to_string = "mesh-id")]
    MeshId,
    /// The SAE passphrase, named and never held.
    #[strum(to_string = "passphrase")]
    Passphrase,
    /// What the profile sets for the link: the regdomain, the link security, the 802.11s settings.
    #[strum(to_string = "link")]
    Link,
    /// The profile's rules for the band: its channel or pairs and its limits.
    #[strum(to_string = "band-rules")]
    Rules,
}

impl TextForm for PlanChange {
    const WHAT: &'static str = "plan change";
}

const _: () = is_kind::<PlanChange>();

/// The parts in which a band's desired plan differs from the one it started with: at least one,
/// each once, in [`PlanChange::VARIANTS`] order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes(NonEmpty<PlanChange>);

impl Changes {
    /// The parts `changed` names, in [`PlanChange::VARIANTS`] order; `None` if it names none.
    pub(crate) fn of(mut changed: impl FnMut(PlanChange) -> bool) -> Option<Self> {
        let parts = PlanChange::VARIANTS
            .iter()
            .copied()
            .filter(|&part| changed(part))
            .collect();
        NonEmpty::try_from_vec(parts).ok().map(Self)
    }

    /// The parts, in [`PlanChange::VARIANTS`] order.
    pub fn iter(&self) -> impl Iterator<Item = PlanChange> + '_ {
        self.0.iter().copied()
    }

    /// Whether `part` changed.
    #[must_use]
    pub fn contains(&self, part: PlanChange) -> bool {
        self.0.contains(&part)
    }
}

impl fmt::Display for Changes {
    /// The parts' text forms, comma-separated: `passphrase, band-rules`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.first())?;
        self.iter()
            .skip(1)
            .try_for_each(|part| write!(f, ", {part}"))
    }
}

/// Why a band is stopped.
#[derive(Debug, Clone, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(StopReasonKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`StopReason`]. The text form is its label."
)]
pub enum StopReason {
    /// Its verdict keeps it down (05 §5.4): only this band goes down (B16).
    #[strum_discriminants(strum(to_string = "verdict-down"))]
    Down(DownReason),
    /// It runs with a plan that differs from the desired one in these parts, and starts again
    /// with the desired one.
    #[strum_discriminants(strum(to_string = "plan-changed"))]
    Changed(Changes),
    /// It has an interface radiod has no record of starting (radiod restarted, or another tool
    /// made it), and the shell did not adopt it (ADR-191), so nothing shows what it runs with; it
    /// starts again from a clean slate.
    #[strum_discriminants(strum(to_string = "unrecorded"))]
    Unrecorded,
    /// It needs a new interface, and its `wpa_supplicant@` unit runs or is unread, so a supplicant
    /// may bring the interface up and join at the driver's default power before its TX power is
    /// set: it is stopped first, whatever radiod's record says (ADR-196 item 4). So is one radiod
    /// has no record of whose link is unread, which may need one: the stop needs no reading of
    /// the link, and the creation waits for it (ADR-225 item 2).
    #[strum_discriminants(strum(to_string = "unit-may-run"))]
    UnitMayRun(MayRun),
    /// Its unit may run on its interface, the formula now gives a lower TX power than the level
    /// radiod knows to be in force (its antenna data or power request changed, 05 §5.3, or its
    /// card's maximum reads lower), and its link is unread, so the level cannot be set on its
    /// interface. The stop goes through its unit, not the interface, and the band starts again at
    /// the formula's level, set before the join (ADR-193), once the link is read (ADR-225 item 3).
    #[strum_discriminants(strum(to_string = "tx-power-lowered"))]
    TxPowerLowered(TxLevelDrop),
    /// Its unit may run, its link is unread, and radiod cannot know the TX power in force: on an
    /// interface the shell adopted it on, its shell keeps bounds and none bounds that interface
    /// (ADR-226 item 6), or a set on its estimated level did not report done (ADR-227); owner
    /// decisions of 2027-01-01. The band starts again, its level set before the join, once the
    /// link is read.
    #[strum_discriminants(strum(to_string = "tx-power-unknown"))]
    TxPowerUnknown(LevelUnknown),
}

/// A TX power level in force and the lower one the formula gives now: `to` is below `from`, which
/// only [`TxLevelDrop::new`] checks, so a drop that rises or stays cannot be built.
///
/// ```
/// use skein_common::radio::TxLevel;
/// use skein_radio_core::TxLevelDrop;
///
/// let (high, low) = (TxLevel::from_dbm(15), TxLevel::from_dbm(13));
/// assert!(TxLevelDrop::new(high, low).is_some());
/// assert_eq!(TxLevelDrop::new(low, high), None);
/// assert_eq!(TxLevelDrop::new(high, high), None);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TxLevelDrop {
    from: TxLevel,
    to: TxLevel,
}

impl TxLevelDrop {
    /// The drop from `from` to `to`; `None` unless `to` is below `from`.
    #[must_use]
    pub const fn new(from: TxLevel, to: TxLevel) -> Option<Self> {
        if to.dbm() < from.dbm() {
            Some(Self { from, to })
        } else {
            None
        }
    }

    /// The level in force.
    #[must_use]
    pub const fn from(self) -> TxLevel {
        self.from
    }

    /// The formula's level, below it.
    #[must_use]
    pub const fn to(self) -> TxLevel {
        self.to
    }
}

impl fmt::Display for TxLevelDrop {
    /// Both levels: `15 dBm to 13 dBm`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} to {}", self.from, self.to)
    }
}

impl StopReason {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(&self) -> StopReasonKind {
        self.into()
    }
}

impl TextForm for StopReasonKind {
    const WHAT: &'static str = "stop reason";
}

const _: () = is_kind::<StopReasonKind>();

impl fmt::Display for StopReason {
    /// Its label, with the down reason's label or the changed parts.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::Down(reason) => write!(f, "{kind} ({})", reason.kind()),
            Self::Changed(changes) => write!(f, "{kind} ({changes})"),
            Self::UnitMayRun(unit) => write!(f, "{kind} ({unit})"),
            Self::Unrecorded => write!(f, "{kind}"),
            Self::TxPowerLowered(drop) => write!(f, "{kind} ({drop})"),
            Self::TxPowerUnknown(why) => write!(f, "{kind} ({why})"),
        }
    }
}

/// Why a band's interface is created (ADR-196): it does not exist, and the band starts in the
/// same plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(CreateInterfaceReasonKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`CreateInterfaceReason`]. The text form is its label."
)]
pub enum CreateInterfaceReason {
    /// The shell read the band's link with no interface, and radiod has no record of making one:
    /// since radiod started, or since it stopped the band. An unread link is no reason: the
    /// creation waits for its reading (ADR-217).
    #[strum_discriminants(strum(to_string = "not-present"))]
    NotPresent,
    /// radiod made the band's interface, or started the band, and the interface is gone (a
    /// driver reload, 05 §5.2's drift).
    #[strum_discriminants(strum(to_string = "gone"))]
    Gone,
    /// The band is stopped before, in the same plan, for a changed plan or an interface radiod
    /// has no record of, and a stop removes its interface. After a stop for a unit that may run
    /// (ADR-196 item 4), the interface keeps its own reason, `not-present` or `gone`.
    #[strum_discriminants(strum(to_string = "after-stop"))]
    AfterStop,
}

impl CreateInterfaceReason {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(self) -> CreateInterfaceReasonKind {
        self.into()
    }
}

impl TextForm for CreateInterfaceReasonKind {
    const WHAT: &'static str = "create-interface reason";
}

const _: () = is_kind::<CreateInterfaceReasonKind>();

impl fmt::Display for CreateInterfaceReason {
    /// Its label.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind())
    }
}

/// Why IPv6 is turned off on a band's interface (ADR-180 items 3 and 9, ADR-210): before the band
/// starts on it, in an earlier plan, so the interface never comes up with IPv6, and whenever it is
/// read on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(Ipv6OffReasonKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of an [`Ipv6OffReason`]. The text form is its label."
)]
pub enum Ipv6OffReason {
    /// The interface is created in the same plan, and a new interface has IPv6 on.
    #[strum_discriminants(strum(to_string = "new-interface"))]
    NewInterface,
    /// The interface's IPv6 is read on.
    #[strum_discriminants(strum(to_string = "read-on"))]
    ReadOn,
    /// The band starts on an interface whose IPv6 is unread.
    #[strum_discriminants(strum(to_string = "unread"))]
    Unread,
}

impl Ipv6OffReason {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(self) -> Ipv6OffReasonKind {
        self.into()
    }
}

impl TextForm for Ipv6OffReasonKind {
    const WHAT: &'static str = "IPv6-off reason";
}

const _: () = is_kind::<Ipv6OffReasonKind>();

impl fmt::Display for Ipv6OffReason {
    /// Its label.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind())
    }
}

/// Why a band's card is set the node's coverage class (04 §4.2, ADR-210).
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(CoverageClassReasonKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`CoverageClassReason`]. The text form is its label."
)]
pub enum CoverageClassReason {
    /// The card reports this class, and the node's distance gives another.
    #[strum_discriminants(strum(to_string = "read-back-differs"))]
    ReadBack(CoverageClass),
}

impl CoverageClassReason {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(self) -> CoverageClassReasonKind {
        self.into()
    }
}

impl TextForm for CoverageClassReasonKind {
    const WHAT: &'static str = "coverage-class reason";
}

const _: () = is_kind::<CoverageClassReasonKind>();

impl fmt::Display for CoverageClassReason {
    /// Its label, with the class read back.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::ReadBack(class) => write!(f, "{kind} ({class})"),
        }
    }
}

/// Why a band's `mesh_nolearn` is set (04 §4.2, ADR-063, ADR-210): after the join, as the kernel
/// refuses it before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(MeshNolearnReasonKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`MeshNolearnReason`]. The text form is its label."
)]
pub enum MeshNolearnReason {
    /// The band has joined, and its `mesh_nolearn` is read off.
    #[strum_discriminants(strum(to_string = "read-off"))]
    ReadOff,
}

impl MeshNolearnReason {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(self) -> MeshNolearnReasonKind {
        self.into()
    }
}

impl TextForm for MeshNolearnReasonKind {
    const WHAT: &'static str = "mesh-nolearn reason";
}

const _: () = is_kind::<MeshNolearnReasonKind>();

impl fmt::Display for MeshNolearnReason {
    /// Its label.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind())
    }
}

/// Why a band is started. A start never shares a plan with a stop or a new interface: it waits
/// for IPv6 to be read off on the interface (ADR-180 item 9), a trigger after it was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(StartReasonKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`StartReason`]. The text form is its label."
)]
pub enum StartReason {
    /// radiod created its interface and has not started it on it: a new band, or one stopped or
    /// given a new interface for a changed plan, an interface radiod had no record of, or one
    /// gone (05 §5.2's drift, §5.3).
    #[strum_discriminants(strum(to_string = "not-started"))]
    NotStarted,
    /// radiod started it, its interface is there (or unread), and its unit is read `inactive` or
    /// `failed`: its `wpa_supplicant` ended, crashed or was stopped from outside, so the band does
    /// not run (ADR-196 item 5).
    #[strum_discriminants(strum(to_string = "unit-stopped"))]
    UnitStopped,
}

impl StartReason {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(self) -> StartReasonKind {
        self.into()
    }
}

impl TextForm for StartReasonKind {
    const WHAT: &'static str = "start reason";
}

const _: () = is_kind::<StartReasonKind>();

impl fmt::Display for StartReason {
    /// Its label.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.kind())
    }
}

/// Why a band's TX power is set (05 §5.2 step 4, ADR-193).
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(TxPowerReasonKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`TxPowerReason`]. The text form is its label."
)]
pub enum TxPowerReason {
    /// The band starts next in the same plan, and its TX power is set before every start, so
    /// that it never joins at the driver's default power (05 §5.2 step 4, ADR-193 item 2).
    #[strum_discriminants(strum(to_string = "before-start"))]
    BeforeStart,
    /// radiod started or adopted the band and knows of no level it set exactly since (the plan's
    /// estimate, its shell's bound, or none), so it sets the formula's level once, even where a
    /// reading after the join shows it, and its record becomes exact (owner decision of
    /// 2027-01-01, ADR-226 item 4).
    #[strum_discriminants(strum(to_string = "not-set"))]
    NotSet,
    /// The driver reads back this level after the join, and the formula gives another (drift
    /// that announces nothing, ADR-183 item 4). Compared only after the join, as mac80211 reports
    /// no level before it (ADR-193 item 1, A12), and only with the card's maximum read too, so
    /// the formula's level is the one the driver can set (ADR-183 item 5).
    #[strum_discriminants(strum(to_string = "read-back-differs"))]
    ReadBack(TxLevel),
    /// radiod set this level, and the formula now gives another: the band's antenna data or power
    /// request changed (05 §5.3), or the card's maximum is read now.
    #[strum_discriminants(strum(to_string = "recorded-differs"))]
    Recorded(TxLevel),
}

impl TxPowerReason {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(self) -> TxPowerReasonKind {
        self.into()
    }
}

impl TextForm for TxPowerReasonKind {
    const WHAT: &'static str = "TX power reason";
}

const _: () = is_kind::<TxPowerReasonKind>();

impl fmt::Display for TxPowerReason {
    /// Its label, with the level it differs from.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::ReadBack(level) | Self::Recorded(level) => write!(f, "{kind} ({level})"),
            Self::BeforeStart | Self::NotSet => write!(f, "{kind}"),
        }
    }
}

/// Why the regdomain is set for a band (05 §5.2 step 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(RegdomainReasonKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`RegdomainReason`]. The text form is its label."
)]
pub enum RegdomainReason {
    /// The band's radio reports this regdomain, and its profile sets another.
    #[strum_discriminants(strum(to_string = "read-back-differs"))]
    ReadBack(Regdomain),
}

impl RegdomainReason {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(self) -> RegdomainReasonKind {
        self.into()
    }
}

impl TextForm for RegdomainReasonKind {
    const WHAT: &'static str = "regdomain reason";
}

const _: () = is_kind::<RegdomainReasonKind>();

impl fmt::Display for RegdomainReason {
    /// Its label, with the regdomain read back.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::ReadBack(regdomain) => write!(f, "{kind} ({regdomain})"),
        }
    }
}

/// Why a band has nothing to do.
#[derive(Debug, Clone, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(SettledKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`Settled`]. The text form is its label."
)]
pub enum Settled {
    /// It runs with the desired plan and TX power, IPv6 off, `mesh_nolearn` on and the node's
    /// coverage class, as far as the readings and radiod's record show.
    #[strum_discriminants(strum(to_string = "runs"))]
    Runs,
    /// Its verdict keeps it down, and it is down.
    #[strum_discriminants(strum(to_string = "down"))]
    Down(DownReason),
    /// It should run, and its link is unread, so the core cannot tell whether its interface
    /// exists: no interface is created nor acted on until an observation reads the link
    /// (ADR-217), as a creation over an interface that exists would fail at every trigger, and
    /// nothing else is left to do: no stop is due and the card is as the node sets it. A running
    /// band gets it in place of [`Settled::Runs`], which the readings cannot show (ADR-225 item 1).
    #[strum_discriminants(strum(to_string = "link-unread"))]
    LinkUnread,
}

impl Settled {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(&self) -> SettledKind {
        self.into()
    }
}

impl TextForm for SettledKind {
    const WHAT: &'static str = "settled reason";
}

const _: () = is_kind::<SettledKind>();

impl fmt::Display for Settled {
    /// Its label, with the down reason's label.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        match self {
            Self::Runs | Self::LinkUnread => write!(f, "{kind}"),
            Self::Down(reason) => write!(f, "{kind} ({})", reason.kind()),
        }
    }
}
