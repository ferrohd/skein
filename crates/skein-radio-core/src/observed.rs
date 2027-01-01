// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the core knows of each band: what the shell read, and radiod's record of what it applied,
//! including a band the shell adopted (ADR-191).

use std::cmp::Ordering;

use skein_common::error::is_kind;
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::{Band, CoverageClass, IfIndex, PerBand, Regdomain, TxLevel};
use skein_config::{Mesh5Plan, Mesh24Plan};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

use crate::plan::{BandAction, TxPowerReason};

/// One value the shell read, or that it has none: there are no kernel reads before S3.02, and a
/// read can fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading<T> {
    /// The shell has no reading.
    Unknown,
    /// The shell read this.
    Known(T),
}

/// A band's mesh interface, as the shell reads it (rtnetlink, `wpa_supplicant`), with its index:
/// the device it is now, which a driver reload or radiod's own stop and creation change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshLink {
    /// The band has no mesh interface.
    NoInterface,
    /// The interface with this index exists, and has not joined a mesh.
    NotJoined(IfIndex),
    /// The interface has joined a mesh, with what the shell reads of it only then.
    Joined(Joined),
}

impl MeshLink {
    /// The index of the band's mesh interface, if it has one.
    const fn interface(self) -> Option<IfIndex> {
        match self {
            Self::NotJoined(interface) | Self::Joined(Joined { interface, .. }) => Some(interface),
            Self::NoInterface => None,
        }
    }
}

/// A band's mesh interface that has joined its mesh, and the readings that mean something only
/// after the join: mac80211 reports no TX level before it (ADR-193 item 1), and the kernel reads
/// `mesh_nolearn`'s defaults before it ([`MeshNolearn`]). So a reading of either on a link that
/// has not joined cannot be made: [`Readings`] holds them only in its link's `Joined`, neither a
/// TX power:
///
/// ```compile_fail,E0560
/// use skein_common::radio::TxLevel;
/// use skein_radio_core::{Reading, Readings};
///
/// let before_the_join = Readings {
///     tx_power: Reading::Known(TxLevel::from_dbm(18)),
///     ..Readings::UNKNOWN
/// };
/// ```
///
/// nor `mesh_nolearn`:
///
/// ```compile_fail,E0560
/// use skein_radio_core::{MeshNolearn, Reading, Readings};
///
/// let before_the_join = Readings {
///     nolearn: Reading::Known(MeshNolearn::Off),
///     ..Readings::UNKNOWN
/// };
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Joined {
    /// The interface's index.
    pub interface: IfIndex,
    /// The TX power the driver reads back (05 §5.2 step 6): in mBm, the [`TxLevel`] at or below
    /// it ([`TxLevel::from_mbm_floor`]), the whole dBm mac80211 sets.
    pub tx_power: Reading<TxLevel>,
    /// The band's `mesh_nolearn` (04 §4.2).
    pub nolearn: Reading<MeshNolearn>,
}

/// A band's `wpa_supplicant@<band>` unit, as the shell reads its `ActiveState` (skein-systemd's
/// `state`, ADR-196 item 4), as far as the core needs it: whether a supplicant may run. The text
/// form is its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnitState {
    /// `inactive`: not started, or stopped.
    #[strum(to_string = "inactive")]
    Inactive,
    /// `failed`: stopped by a failure. It runs nothing: systemd enters `failed` only once the
    /// unit's processes are gone and no restart follows (ADR-196 item 4).
    #[strum(to_string = "failed")]
    Failed,
    /// Any other `ActiveState` (`active`, `activating`, `reloading`, `deactivating`,
    /// `maintenance`, `refreshing`): its processes may run.
    #[strum(to_string = "running")]
    Running,
}

impl TextForm for UnitState {
    const WHAT: &'static str = "unit state";
}

const _: () = is_kind::<UnitState>();

/// IPv6 on a band's mesh interface, as the shell reads its `disable_ipv6` sysctl, with the
/// interface's index (ADR-180 items 3 and 9): a new interface has it on, and a move into another
/// network namespace turns it on again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ipv6 {
    /// `disable_ipv6` is 0 on this interface.
    On(IfIndex),
    /// `disable_ipv6` is 1 on this interface.
    Off(IfIndex),
}

/// Proof that the shell read IPv6 off on a band's interface (ADR-180 item 9), which a start takes:
/// radiod starts a band, whose supplicant brings the interface up, only once it has read IPv6 off
/// on it. Only this module mints one, from that reading ([`Readings`]' `ipv6`), and only where it
/// names the interface the link reading names: a reading of another index, as one from before a
/// driver reload, mints none. It names the interface by its index, so a proof of an interface
/// since deleted or moved away names a device the shell no longer finds, and the start fails with
/// its reason rather than bring up another.
///
/// ```compile_fail,E0624
/// use std::num::NonZeroU32;
///
/// use skein_common::radio::IfIndex;
/// use skein_radio_core::Ipv6Off;
///
/// let proof = Ipv6Off::read(IfIndex::new(NonZeroU32::MIN));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ipv6Off {
    interface: IfIndex,
}

impl Ipv6Off {
    /// The proof for `interface`, read with IPv6 off.
    const fn read(interface: IfIndex) -> Self {
        Self { interface }
    }

    /// The interface IPv6 was read off on.
    #[must_use]
    pub const fn interface(self) -> IfIndex {
        self.interface
    }
}

/// A band's `mesh_nolearn` mesh parameter, as the shell reads it (04 §4.2, ADR-063). Before the
/// join the kernel reads its defaults and refuses a change (`ENOLINK`; Linux 7.4
/// `net/wireless/nl80211.c:10736-10738`, `:11116-11117`), so only a joined link holds it
/// ([`Joined`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshNolearn {
    /// 1: the mesh learns no path from the frames it forwards.
    On,
    /// 0, the kernel's default.
    Off,
}

/// The coverage class of a band's card, as the shell reads it from its wiphy (04 §4.2, ADR-210),
/// or why the card is set none: its quirk module's answer, which the shell hands the core as
/// observed hardware (ADR-185 item 3, ADR-211).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    /// The card's class.
    Class(CoverageClass),
    /// The card has no coverage class to set: mac80211 refuses one (`EOPNOTSUPP`) where the
    /// driver has no `set_coverage_class`, as `mac80211_hwsim` (Linux 7.4
    /// `net/mac80211/driver-ops.h:431-434`).
    Unsupported,
    /// The quirk module reads the card's coverage class `Unverified` (ADR-211 item 2): where it
    /// can be set is decided at WPR, as mt7996e drops a class set while its phy is not running
    /// (Linux 7.4 `mt7996/mac.c:2139-2140`, ADR-210 item 4).
    Unverified,
}

/// Why a band's unit may run a supplicant: it runs, or its state is unread (ADR-196 item 4).
/// The text form is its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MayRun {
    /// It runs, or is starting, stopping or reloading.
    #[strum(to_string = "running")]
    Running,
    /// Its state is unread.
    #[strum(to_string = "unread")]
    Unread,
}

impl TextForm for MayRun {
    const WHAT: &'static str = "unit that may run";
}

const _: () = is_kind::<MayRun>();

/// What the shell read of one band. Values are in their units' own rounding, so the core compares
/// them exactly (ADR-183 item 5, ADR-116), as [`Joined::tx_power`] says of a TX power.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readings {
    /// The band's mesh interface; once it has joined, with its TX power and `mesh_nolearn`
    /// ([`Joined`]).
    pub link: Reading<MeshLink>,
    /// The highest TX power the driver allows on the band's channel, already capped by the loaded
    /// regdb (05 §2.3 `card_max`).
    pub card_max: Reading<TxLevel>,
    /// The regdomain the band's radio reports (05 §5.2 step 2).
    pub regdomain: Reading<Regdomain>,
    /// The state of the band's `wpa_supplicant@<band>` unit (ADR-196 item 4): its unit outlives
    /// a driver reload and radiod's restarts, and brings a reappearing interface up.
    pub unit: Reading<UnitState>,
    /// IPv6 on the band's interface, with the index it was read on (ADR-180 items 3 and 9); it
    /// counts only where it names the interface `link` names.
    pub ipv6: Reading<Ipv6>,
    /// The coverage class of the band's card (04 §4.2, ADR-210).
    pub coverage: Reading<Coverage>,
}

impl Readings {
    /// No reading at all: the shell's before it reads the kernel (S3.02).
    pub const UNKNOWN: Self = Self {
        link: Reading::Unknown,
        card_max: Reading::Unknown,
        regdomain: Reading::Unknown,
        unit: Reading::Unknown,
        ipv6: Reading::Unknown,
        coverage: Reading::Unknown,
    };

    /// Whether the band has a mesh interface, as far as the shell read it.
    pub(crate) const fn has_interface(self) -> bool {
        self.interface().is_some()
    }

    /// The index of the band's mesh interface, if the shell read one.
    const fn interface(self) -> Option<IfIndex> {
        match self.link {
            Reading::Known(link) => link.interface(),
            Reading::Unknown => None,
        }
    }

    /// IPv6 on the band's interface: the IPv6 reading where it names the interface the link
    /// reading names (ADR-180 item 9). A reading of another index, as one from before a driver
    /// reload, or with the interface unread or gone, says nothing of the interface the band has
    /// now.
    pub(crate) fn ipv6_of_interface(self) -> Reading<Ipv6> {
        let read = match self.ipv6 {
            Reading::Known(Ipv6::On(index) | Ipv6::Off(index)) => Some(index),
            Reading::Unknown => None,
        };
        match (self.interface(), read) {
            (Some(link), Some(read)) if link == read => self.ipv6,
            (Some(_) | None, Some(_) | None) => Reading::Unknown,
        }
    }

    /// Why the band's unit may run a supplicant, unless the shell read it stopped, `inactive` or
    /// `failed`, when it runs nothing (ADR-196 item 4).
    pub(crate) const fn unit_may_run(self) -> Option<MayRun> {
        match self.unit {
            Reading::Known(UnitState::Inactive | UnitState::Failed) => None,
            Reading::Known(UnitState::Running) => Some(MayRun::Running),
            Reading::Unknown => Some(MayRun::Unread),
        }
    }

    /// Whether the shell read the band's unit stopped, `inactive` or `failed`: its supplicant runs
    /// nothing (ADR-196 items 4 and 5). Unread, it may run.
    pub(crate) const fn unit_is_stopped(self) -> bool {
        self.unit_may_run().is_none()
    }

    /// The proof that IPv6 is off on the band's interface, if the shell read it off on the
    /// interface the link reading names (ADR-180 item 9).
    pub(crate) fn ipv6_off(self) -> Option<Ipv6Off> {
        match self.ipv6_of_interface() {
            Reading::Known(Ipv6::Off(interface)) => Some(Ipv6Off::read(interface)),
            Reading::Known(Ipv6::On(_)) | Reading::Unknown => None,
        }
    }
}

/// A TX power bound radiod's shell keeps for a band's interface across radiod's restarts, in its
/// runtime directory (ADR-226, ADR-209): at or above the level in force on that interface. Only a
/// set that reported done creates one, at its level; before each later set on that interface the
/// shell raises it to the new level where that is higher, and a set that fails never lowers it,
/// so a crash at any point leaves a level at or above the one in force. It names the interface by
/// its index, which Linux does not reuse within a boot; the runtime directory does not survive a
/// reboot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelBound {
    interface: IfIndex,
    at_most: TxLevel,
}

impl LevelBound {
    /// `at_most`, at or above the level in force on `interface`.
    #[must_use]
    pub const fn new(interface: IfIndex, at_most: TxLevel) -> Self {
        Self { interface, at_most }
    }

    /// The interface it bounds the level of.
    #[must_use]
    pub const fn interface(self) -> IfIndex {
        self.interface
    }

    /// The level, at or above the one in force.
    #[must_use]
    pub const fn at_most(self) -> TxLevel {
        self.at_most
    }
}

/// What the shell hands of the TX power bound it keeps for a band (ADR-226). A read of the shell's
/// own file, not the kernel's, with a failure of its own: [`Reading`] has none, as a failed kernel
/// read is [`Reading::Unknown`], while here a failed read must differ from none handed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LevelBoundReading {
    /// It hands none: it keeps no bounds yet, as before ADR-226's shell part (#969). An adopted
    /// band's level in force is its plan's formula level, as before.
    Unread,
    /// It keeps bounds, and could not read them: its file is unreadable or malformed.
    Failed,
    /// It read its bounds: the band's, if one is kept for it. A file that does not exist, as
    /// before radiod's first set in a boot, keeps none.
    Read(Option<LevelBound>),
}

/// What radiod knows of the TX power on a band's interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownLevel {
    /// A set of this level reported done: the level on the interface.
    Set(TxLevel),
    /// At most this level: a bound its shell kept (ADR-226). The planner treats it as no level set,
    /// and sets the formula's level once, read back at it or not, so the record becomes exact; the
    /// TX-power stop takes it as the level in force.
    AtMost(TxLevel),
}

impl KnownLevel {
    /// The level, exact or an upper bound: the level in force for the TX-power stop (ADR-225
    /// item 3).
    #[must_use]
    pub const fn ceiling(self) -> TxLevel {
        match self {
            Self::Set(level) | Self::AtMost(level) => level,
        }
    }

    /// The higher of the two, as both are at or above the level in force (ADR-226 item 5); of two
    /// at one level, the exact one.
    fn higher(self, other: Self) -> Self {
        match self.ceiling().cmp(&other.ceiling()) {
            Ordering::Less => other,
            Ordering::Greater => self,
            Ordering::Equal => match (self, other) {
                (Self::Set(_), Self::Set(_) | Self::AtMost(_)) => self,
                (Self::AtMost(_), Self::Set(_) | Self::AtMost(_)) => other,
            },
        }
    }
}

/// Why radiod cannot know the TX power in force on a band: one it adopted while its shell keeps
/// bounds (ADR-226 item 6), or one whose estimated level a set that did not report done may have
/// changed (ADR-227). The text form is its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LevelUnknown {
    /// The shell read its bounds, and none bounds the band's interface: none for the band, or one
    /// for another interface.
    #[strum(to_string = "not-kept")]
    NotKept,
    /// The shell could not read its bounds.
    #[strum(to_string = "unreadable")]
    Unreadable,
    /// A set on a band whose level radiod only estimated did not report done: it may have applied,
    /// and the estimate bounds nothing (ADR-227).
    #[strum(to_string = "set-failed")]
    SetFailed,
}

impl TextForm for LevelUnknown {
    const WHAT: &'static str = "unknown TX power level";
}

const _: () = is_kind::<LevelUnknown>();

/// The TX power of a band radiod started or adopted, as far as it knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartedLevel {
    /// It knows of no level set: a start at the driver's default (L5), or an adoption while the
    /// shell hands no bounds. The plan's formula level estimates the level in force, and the
    /// planner sets it once, as for a bound.
    Estimated,
    /// It knows this of it.
    Known(KnownLevel),
    /// It cannot know it: an adoption while the shell keeps bounds, with none for the band's
    /// interface, or none readable (ADR-226 item 6), or a set that did not report done on an
    /// estimated level (ADR-227). While its link is unread and its unit may run, the band is
    /// stopped; once the link is read, the formula's level is set, as for a bound.
    Unknown(LevelUnknown),
}

/// The level an adoption records (ADR-226 items 3 and 5 to 7), of the level radiod set on its own
/// interface, `own`, and the bound its shell kept for the band, `kept`, which counts on
/// `interface`, the band's link as read, alone. With the shell handing no bounds, `own`, or the
/// plan's estimate. With a bound for `interface`, the higher of it and `own`, as both are at or
/// above the level in force. With none for `interface`, or none readable, unknown, `own` or not:
/// a higher set that did not report done may have left it above `own`.
fn adopted_level(
    own: Option<KnownLevel>,
    kept: LevelBoundReading,
    interface: Option<IfIndex>,
) -> StartedLevel {
    let kept = match kept {
        LevelBoundReading::Read(Some(bound)) if interface == Some(bound.interface()) => {
            KnownLevel::AtMost(bound.at_most())
        }
        // One of another index bounds an interface that is gone (ADR-226 item 3).
        LevelBoundReading::Read(Some(_) | None) => {
            return StartedLevel::Unknown(LevelUnknown::NotKept);
        }
        LevelBoundReading::Failed => return StartedLevel::Unknown(LevelUnknown::Unreadable),
        LevelBoundReading::Unread => {
            return own.map_or(StartedLevel::Estimated, StartedLevel::Known);
        }
    };
    StartedLevel::Known(own.map_or(kept, |own| own.higher(kept)))
}

/// radiod's record of what it applied to a band. No read-back shows the passphrase a band joined
/// with (radiod writes it into `wpa_supplicant`'s configuration, S3.04), so the core compares the
/// desired plan with the one it started the band with. `P` is the band's plan: the validator's, as
/// the start action carried it, or as the shell's adoption check passed for it, sharing the
/// passphrase (ADR-115 item 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied<P> {
    /// radiod has neither started the band nor adopted it since it started itself, or it stopped
    /// it since.
    Stopped,
    /// radiod created the band's interface (ADR-196) and has not started the band on it: its
    /// start failed, or did not run. The interface is radiod's own, so the next start does not
    /// stop it first.
    InterfaceCreated {
        /// The TX power radiod set on it before a start that did not report done, if it did: a
        /// start that timed out may have come up all the same (ADR-192), so it is the level in
        /// force for the TX-power stop (ADR-225 item 3). It never lets a start skip its set: every
        /// start sets the level again (ADR-193 item 2).
        tx_power: Option<KnownLevel>,
    },
    /// radiod started the band with `plan`, or adopted it running as `plan` has it (ADR-191).
    Started {
        /// The plan the band started or was adopted with.
        plan: P,
        /// The TX power radiod set right before the start or since, or what an adoption knows of
        /// it.
        tx_power: StartedLevel,
    },
}

impl<P> Applied<P> {
    /// The record with its plan through `f`, e.g. without it for the status.
    pub fn map<Q>(self, f: impl FnOnce(P) -> Q) -> Applied<Q> {
        match self {
            Self::Stopped => Applied::Stopped,
            Self::InterfaceCreated { tx_power } => Applied::InterfaceCreated { tx_power },
            Self::Started { plan, tx_power } => Applied::Started {
                plan: f(plan),
                tx_power,
            },
        }
    }

    /// The same record borrowing the plan.
    pub const fn as_ref(&self) -> Applied<&P> {
        match self {
            Self::Stopped => Applied::Stopped,
            Self::InterfaceCreated { tx_power } => Applied::InterfaceCreated {
                tx_power: *tx_power,
            },
            Self::Started { plan, tx_power } => Applied::Started {
                plan,
                tx_power: *tx_power,
            },
        }
    }

    /// The record after a set of `level` on the band's interface did not report done, with the
    /// level read back before it, `read`, if its reason has one (ADR-227): the set may have
    /// applied, as no failure tells a timeout from a refusal (ADR-192). An exact level or a bound
    /// becomes a bound at the highest of it, `read` and `level`; an estimate becomes unknown, as
    /// it bounds nothing; an unknown level stays unknown; radiod's own interface with no level
    /// yet is bounded at `level` and `read`. A band radiod stopped has no level.
    fn with_failed_tx_power(self, level: TxLevel, read: Option<TxLevel>) -> Self {
        let bound = |old: Option<TxLevel>| {
            KnownLevel::AtMost([old, read].into_iter().flatten().fold(level, Ord::max))
        };
        match self {
            Self::Started { plan, tx_power } => Self::Started {
                plan,
                tx_power: match tx_power {
                    StartedLevel::Known(known) => StartedLevel::Known(bound(Some(known.ceiling()))),
                    StartedLevel::Estimated => StartedLevel::Unknown(LevelUnknown::SetFailed),
                    StartedLevel::Unknown(why) => StartedLevel::Unknown(why),
                },
            },
            Self::InterfaceCreated { tx_power } => Self::InterfaceCreated {
                tx_power: Some(bound(tx_power.map(KnownLevel::ceiling))),
            },
            Self::Stopped => Self::Stopped,
        }
    }

    /// The record with the TX power set to `level` on the band's interface, a set that reported
    /// done, which a band radiod stopped has none of.
    fn with_tx_power(self, level: TxLevel) -> Self {
        match self {
            Self::Started { plan, tx_power: _ } => Self::Started {
                plan,
                tx_power: StartedLevel::Known(KnownLevel::Set(level)),
            },
            Self::InterfaceCreated { tx_power: _ } => Self::InterfaceCreated {
                tx_power: Some(KnownLevel::Set(level)),
            },
            Self::Stopped => Self::Stopped,
        }
    }
}

/// radiod's record while it takes in one run's actions, in their order. A TX power set before a
/// start (ADR-193) is carried by the start that follows into the record: the band starts at that
/// level. If the start does not report done, the set did, so the record keeps its level as the
/// interface's, in force for the TX-power stop (ADR-225 item 3): a start that timed out may have
/// come up all the same (ADR-192). It never lets a start skip its set: a band is set its level
/// again before every start (ADR-193 item 2). A TX power set that did not report done may have
/// applied too, so its level bounds the one in force (ADR-227).
enum Recording<P> {
    /// What radiod applied.
    Applied(Applied<P>),
    /// What radiod applied, and the level just set for the start that follows.
    BeforeStart {
        /// The record before the level.
        record: Applied<P>,
        /// The level set.
        level: TxLevel,
    },
}

impl<P> Recording<P> {
    /// The record after `action` ran. A regdomain, a coverage class, IPv6 and `mesh_nolearn` are
    /// read back, so their actions leave no record.
    fn after(self, action: BandAction<P>) -> Self {
        match action {
            BandAction::Stop { reason: _ } => Self::Applied(Applied::Stopped),
            // Before the TX power and the start, which take the interface from here.
            BandAction::CreateInterface { reason: _ } => {
                Self::Applied(Applied::InterfaceCreated { tx_power: None })
            }
            BandAction::SetRegdomain {
                regdomain: _,
                reason: _,
            }
            | BandAction::SetCoverageClass {
                class: _,
                reason: _,
            }
            | BandAction::Ipv6Off { reason: _ }
            | BandAction::SetMeshNolearn { reason: _ } => self,
            BandAction::SetTxPower {
                power,
                interface: _,
                reason,
            } => match reason {
                TxPowerReason::BeforeStart => Self::BeforeStart {
                    record: self.into_record(),
                    level: power.level(),
                },
                TxPowerReason::NotSet | TxPowerReason::ReadBack(_) | TxPowerReason::Recorded(_) => {
                    Self::Applied(self.into_record().with_tx_power(power.level()))
                }
            },
            BandAction::Start {
                plan,
                ipv6_off: _,
                reason: _,
            } => {
                let tx_power = match self {
                    Self::Applied(_) => StartedLevel::Estimated,
                    Self::BeforeStart { record: _, level } => {
                        StartedLevel::Known(KnownLevel::Set(level))
                    }
                };
                Self::Applied(Applied::Started { plan, tx_power })
            }
        }
    }

    /// The record after `action`, the one that failed after the run's others (ADR-227). A TX power
    /// set that did not report done may have applied, so its level bounds the one in force
    /// ([`Applied::with_failed_tx_power`]); any other failed action leaves no record, as before.
    fn after_failed(self, action: &BandAction<()>) -> Self {
        match action {
            BandAction::SetTxPower {
                power,
                interface: _,
                reason,
            } => {
                let read = match *reason {
                    TxPowerReason::ReadBack(read) => Some(read),
                    TxPowerReason::BeforeStart
                    | TxPowerReason::NotSet
                    | TxPowerReason::Recorded(_) => None,
                };
                Self::Applied(self.into_record().with_failed_tx_power(power.level(), read))
            }
            BandAction::Stop { reason: _ }
            | BandAction::SetRegdomain {
                regdomain: _,
                reason: _,
            }
            | BandAction::SetCoverageClass {
                class: _,
                reason: _,
            }
            | BandAction::CreateInterface { reason: _ }
            | BandAction::Ipv6Off { reason: _ }
            | BandAction::Start {
                plan: (),
                ipv6_off: _,
                reason: _,
            }
            | BandAction::SetMeshNolearn { reason: _ } => self,
        }
    }

    /// The record once the run's actions are in. A level set for a start that did not report done
    /// is the interface's: the set reported done, whether the start came up or not.
    fn into_record(self) -> Applied<P> {
        match self {
            Self::Applied(record) => record,
            Self::BeforeStart { record, level } => record.with_tx_power(level),
        }
    }
}

/// What the core knows of one band: what the shell read, and what radiod applied. `P` is the
/// band's plan.
#[derive(Debug, Clone)]
pub struct ObservedBand<P> {
    readings: Readings,
    applied: Applied<P>,
}

impl<P> ObservedBand<P> {
    /// A band radiod has applied nothing to, and the shell has not read.
    const fn at_start() -> Self {
        Self {
            readings: Readings::UNKNOWN,
            applied: Applied::Stopped,
        }
    }

    /// What the shell read last.
    #[must_use]
    pub const fn readings(&self) -> &Readings {
        &self.readings
    }

    /// What radiod applied.
    #[must_use]
    pub const fn applied(&self) -> &Applied<P> {
        &self.applied
    }

    /// Records the actions that ran, in their order, and the one that failed after them, if one
    /// did (ADR-227).
    fn record(
        &mut self,
        done: impl IntoIterator<Item = BandAction<P>>,
        failed: Option<&BandAction<()>>,
    ) {
        let record = std::mem::replace(&mut self.applied, Applied::Stopped);
        let recording = done
            .into_iter()
            .fold(Recording::Applied(record), Recording::after);
        self.applied = match failed {
            Some(action) => recording.after_failed(action),
            None => recording,
        }
        .into_record();
    }

    /// Records a band the shell adopted as radiod's record would be after starting it itself
    /// (ADR-191 item 1): started with the plan the shell's check passed for, and no exact TX
    /// power, so the formula's level is set once its link is read, or before its next start
    /// (ADR-226 item 4).
    /// Only a band radiod has no record of starting is adopted, which includes one whose interface
    /// radiod created (its start may have failed while the unit still came up, ADR-192). The
    /// record's level is the level in force for the TX-power stop (ADR-225 item 3): the one radiod
    /// set on its own interface, the bound its shell kept for the band's interface, `kept`, the
    /// higher of the two, or unknown, after radiod's restart and within a run alike (ADR-226 items
    /// 3 and 5 to 7, [`adopted_level`]). A start radiod recorded stands, as it knows the level radiod
    /// set. An adoption whose own readings do not show the band's interface and its unit running
    /// contradicts ADR-191 item 1 and is refused: the band is then planned as one radiod has no
    /// record of.
    /// "Running" is the core's `UnitState::Running`, which also covers `activating` and
    /// `deactivating`, which ADR-191 item 1's "active" would refuse; ADR-197's check in S3.04
    /// takes the full `ActiveState`.
    fn adopt(&mut self, adopted: Adopted<P>, kept: LevelBoundReading) -> Adoption {
        let interface = match self.readings.link {
            Reading::Known(MeshLink::NotJoined(_) | MeshLink::Joined(_)) => Ok(()),
            Reading::Known(MeshLink::NoInterface) => Err(Adoption::NoInterface),
            Reading::Unknown => Err(Adoption::InterfaceUnread),
        };
        let unit = match self.readings.unit {
            Reading::Known(UnitState::Running) => Ok(()),
            Reading::Known(UnitState::Inactive | UnitState::Failed) => {
                Err(Adoption::UnitNotRunning)
            }
            Reading::Unknown => Err(Adoption::UnitUnread),
        };
        // radiod set it on its own interface: the level in force, as for a start it recorded
        // (ADR-225 item 3).
        let own = match &self.applied {
            Applied::InterfaceCreated { tx_power } => *tx_power,
            Applied::Stopped | Applied::Started { .. } => None,
        };
        let level = adopted_level(own, kept, self.readings.interface());
        match (&self.applied, interface.and(unit)) {
            (
                Applied::Started {
                    plan: _,
                    tx_power: _,
                },
                _,
            ) => Adoption::RecordKept,
            (Applied::Stopped | Applied::InterfaceCreated { .. }, Err(refused)) => refused,
            (Applied::Stopped | Applied::InterfaceCreated { .. }, Ok(())) => {
                self.applied = Applied::Started {
                    plan: *adopted.plan,
                    tx_power: level,
                };
                Adoption::Recorded
            }
        }
    }
}

/// The shell's proof that a band radiod has no record of runs as `plan` has it (ADR-191 item 1):
/// its `wpa_supplicant@<band>` unit is active; its interface exists with the band's MAC on the
/// band's wiphy; once joined, its channel and width read back as `plan`'s; its configuration file
/// is byte-identical to the one radiod renders from `plan`; and the running `wpa_supplicant`
/// reports that file's `id_str`. The core records such a band as started with `plan`, instead of
/// stopping and starting it (`unrecorded`); the planner then treats it as any band it started: a
/// plan that differs from the desired one starts it again, and its TX power reconciles.
///
/// The core never makes one from its own state: from S3.04 the core decides an adoption itself,
/// from what the shell read, and that decision is the only constructor (ADR-197); until then the
/// shell's adoption check builds one through [`Adopted::checked`]. Its field is private, so code
/// outside the crate makes one only through [`Adopted::checked`]:
///
/// ```compile_fail,E0451
/// use skein_radio_core::Adopted;
///
/// let adopted = Adopted { plan: Box::new(()) };
/// ```
#[derive(Debug)]
pub struct Adopted<P> {
    // Boxed, so an observation stays small whether it adopts a band or not.
    plan: Box<P>,
}

impl<P> Adopted<P> {
    /// The band the shell found running, once every check of ADR-191 item 1 passed for `plan`,
    /// the validator's plan of the band from the desired state the shell gave the core. It is
    /// the shell's to call, and only from its adoption check: nothing else may claim an adoption,
    /// as the core then trusts the band's `wpa_supplicant` to run `plan`'s passphrase.
    ///
    /// It is public until S3.04 (ADR-197 item 4). Then the core decides adoption: ADR-191's checks
    /// become one pure function of the core over the shell's reads (the unit's state, the
    /// interface's MAC and wiphy, the channel and width once joined, the configuration file's
    /// bytes and the reported `id_str`), comparing the file with the one it renders from the
    /// desired plan, and that function replaces this constructor (ADR-197 items 1 and 2).
    #[must_use]
    pub fn checked(plan: P) -> Self {
        Self {
            plan: Box::new(plan),
        }
    }
}

/// What an adoption the shell handed the core came to (ADR-191), for the shell's log and the
/// status. The text form is its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Adoption {
    /// Recorded as started with the plan the shell's check passed for.
    #[strum(to_string = "recorded")]
    Recorded,
    /// radiod has a record of starting the band, which stands.
    #[strum(to_string = "record-kept")]
    RecordKept,
    /// Refused: the observation's own readings show no interface for the band, while ADR-191
    /// item 1 requires one.
    #[strum(to_string = "no-interface")]
    NoInterface,
    /// Refused: the observation's own readings have the band's interface unread.
    #[strum(to_string = "interface-unread")]
    InterfaceUnread,
    /// Refused: the observation's own readings show the band's unit inactive or failed, while
    /// ADR-191 item 1 requires it active.
    #[strum(to_string = "unit-not-running")]
    UnitNotRunning,
    /// Refused: the observation's own readings have the band's unit unread.
    #[strum(to_string = "unit-unread")]
    UnitUnread,
}

impl TextForm for Adoption {
    const WHAT: &'static str = "adoption";
}

const _: () = is_kind::<Adoption>();

/// What the shell hands back after a [`Command::Observe`](crate::Command::Observe): each band's
/// readings, which replace those before (the parts it did not read again as it last read them),
/// and each band it adopted (ADR-191), at radiod's start or whenever it finds a band running that
/// radiod has no record of, with what the shell read of the TX power bounds it keeps (ADR-226).
#[derive(Debug)]
pub struct Observation {
    readings: PerBand<Readings>,
    mesh24: Option<Adopted<Mesh24Plan>>,
    mesh5: Option<Adopted<Mesh5Plan>>,
    level_bounds: PerBand<LevelBoundReading>,
}

impl Observation {
    /// These readings, with no band adopted.
    #[must_use]
    pub const fn new(readings: PerBand<Readings>) -> Self {
        Self {
            readings,
            mesh24: None,
            mesh5: None,
            level_bounds: PerBand::new(LevelBoundReading::Unread, LevelBoundReading::Unread),
        }
    }

    /// The same, with what the shell read of the TX power bounds it keeps for each band's interface
    /// across radiod's restarts (ADR-226). The core takes a band's only when it records an adoption
    /// of it (ADR-226 items 3 and 5 to 7); a shell that keeps bounds hands them with every
    /// observation, as each may adopt a band (ADR-226, the shell's contract, item 1).
    #[must_use]
    pub fn with_level_bounds(self, level_bounds: PerBand<LevelBoundReading>) -> Self {
        Self {
            level_bounds,
            ..self
        }
    }

    /// The same, with `mesh24` adopted.
    #[must_use]
    pub fn adopting_mesh24(self, adopted: Adopted<Mesh24Plan>) -> Self {
        Self {
            mesh24: Some(adopted),
            ..self
        }
    }

    /// The same, with `mesh5` adopted.
    #[must_use]
    pub fn adopting_mesh5(self, adopted: Adopted<Mesh5Plan>) -> Self {
        Self {
            mesh5: Some(adopted),
            ..self
        }
    }
}

impl From<PerBand<Readings>> for Observation {
    /// These readings, with no band adopted.
    fn from(readings: PerBand<Readings>) -> Self {
        Self::new(readings)
    }
}

/// What the core knows of each band (ADR-175 item 4): what the shell read, and radiod's record of
/// what it applied. Any part may be unknown.
#[derive(Debug, Clone)]
pub struct Observed {
    mesh24: ObservedBand<Mesh24Plan>,
    mesh5: ObservedBand<Mesh5Plan>,
}

impl Observed {
    /// radiod at start: it has applied nothing, and the shell has read nothing yet (ADR-183
    /// item 1).
    #[must_use]
    pub const fn at_start() -> Self {
        Self {
            mesh24: ObservedBand::at_start(),
            mesh5: ObservedBand::at_start(),
        }
    }

    /// What the core knows of `mesh24`.
    #[must_use]
    pub const fn mesh24(&self) -> &ObservedBand<Mesh24Plan> {
        &self.mesh24
    }

    /// What the core knows of `mesh5`.
    #[must_use]
    pub const fn mesh5(&self) -> &ObservedBand<Mesh5Plan> {
        &self.mesh5
    }

    /// What the shell read of each band, which replaces what it read before.
    pub(crate) fn read(&mut self, readings: PerBand<Readings>) {
        self.mesh24.readings = readings[Band::Mesh24];
        self.mesh5.readings = readings[Band::Mesh5];
    }

    /// What the shell observed: each band's readings, and each band it adopted; gives what each
    /// adoption came to.
    pub(crate) fn observe(&mut self, observation: Observation) -> PerBand<Option<Adoption>> {
        let Observation {
            readings,
            mesh24,
            mesh5,
            level_bounds,
        } = observation;
        self.read(readings);
        PerBand::new(
            mesh24.map(|adopted| self.mesh24.adopt(adopted, level_bounds[Band::Mesh24])),
            mesh5.map(|adopted| self.mesh5.adopt(adopted, level_bounds[Band::Mesh5])),
        )
    }

    /// Records the actions that ran on each band, in their order: only a run's report
    /// ([`Ran`](crate::Ran)) has them.
    pub(crate) fn record(
        &mut self,
        mesh24: impl IntoIterator<Item = BandAction<Mesh24Plan>>,
        mesh24_failed: Option<&BandAction<()>>,
        mesh5: impl IntoIterator<Item = BandAction<Mesh5Plan>>,
        mesh5_failed: Option<&BandAction<()>>,
    ) {
        self.mesh24.record(mesh24, mesh24_failed);
        self.mesh5.record(mesh5, mesh5_failed);
    }
}

#[cfg(test)]
mod tests;
