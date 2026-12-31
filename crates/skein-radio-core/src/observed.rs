// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the core knows of each band: what the shell read, and radiod's record of what it applied.

use skein_common::config::{Mesh5Plan, Mesh24Plan};
use skein_common::name::{TextForm, UnknownName};
use skein_common::radio::{Band, PerBand};
use skein_common::regulatory::Regdomain;
use skein_common::tx_power::TxLevel;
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

/// A band's mesh interface, as the shell reads it (rtnetlink, `wpa_supplicant`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshLink {
    /// The band has no mesh interface.
    NoInterface,
    /// The interface exists, and has not joined a mesh.
    NotJoined,
    /// The interface has joined a mesh.
    Joined,
}

/// A band's `wpa_supplicant@<band>` unit, as the shell reads its `ActiveState` (skein-systemd's
/// `state`, ADR-196 item 4), as far as the core needs it: whether a supplicant may run. The text
/// form is its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// Why a band's unit may run a supplicant: it runs, or its state is unread (ADR-196 item 4).
/// The text form is its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// What the shell read of one band. Values are in their units' own rounding, so the core compares
/// them exactly (ADR-183 item 5, ADR-116): a TX power the driver reads back in mBm is the
/// [`TxLevel`] at or below it ([`TxLevel::from_mbm_floor`]), the whole dBm mac80211 sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readings {
    /// The band's mesh interface.
    pub link: Reading<MeshLink>,
    /// The TX power the driver reads back (05 §5.2 step 6): after the join only, as mac80211
    /// reports none before it (ADR-193 item 1).
    pub tx_power: Reading<TxLevel>,
    /// The highest TX power the driver allows on the band's channel, already capped by the loaded
    /// regdb (05 §2.3 `card_max`).
    pub card_max: Reading<TxLevel>,
    /// The regdomain the band's radio reports (05 §5.2 step 2).
    pub regdomain: Reading<Regdomain>,
    /// The state of the band's `wpa_supplicant@<band>` unit (ADR-196 item 4): its unit outlives
    /// a driver reload and radiod's restarts, and brings a reappearing interface up.
    pub unit: Reading<UnitState>,
}

impl Readings {
    /// No reading at all: the shell's before it reads the kernel (S3.02).
    pub const UNKNOWN: Self = Self {
        link: Reading::Unknown,
        tx_power: Reading::Unknown,
        card_max: Reading::Unknown,
        regdomain: Reading::Unknown,
        unit: Reading::Unknown,
    };

    /// Whether the band has a mesh interface, as far as the shell read it.
    pub(crate) const fn has_interface(self) -> bool {
        match self.link {
            Reading::Known(MeshLink::NotJoined | MeshLink::Joined) => true,
            Reading::Known(MeshLink::NoInterface) | Reading::Unknown => false,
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

    /// Whether the band has joined its mesh, as far as the shell read it.
    pub(crate) const fn has_joined(self) -> bool {
        match self.link {
            Reading::Known(MeshLink::Joined) => true,
            Reading::Known(MeshLink::NoInterface | MeshLink::NotJoined) | Reading::Unknown => false,
        }
    }
}

/// radiod's record of what it applied to a band. No read-back shows the passphrase a band joined
/// with (radiod writes it into `wpa_supplicant`'s configuration, S3.04), so the core compares the
/// desired plan with the one it started the band with. `P` is the band's plan: the validator's, as
/// the start action carried it, sharing the passphrase (ADR-115 item 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied<P> {
    /// radiod has not started the band since it started itself, or stopped it since.
    Stopped,
    /// radiod created the band's interface (ADR-196) and has not started the band on it: its
    /// start failed, or did not run. The interface is radiod's own, so the next start does not
    /// stop it first.
    InterfaceCreated,
    /// radiod started the band with `plan`.
    Started {
        /// The plan the band started with.
        plan: P,
        /// The TX power radiod set right before the start or since, if it did.
        tx_power: Option<TxLevel>,
    },
}

impl<P> Applied<P> {
    /// The record with its plan through `f`, e.g. without it for the status.
    pub fn map<Q>(self, f: impl FnOnce(P) -> Q) -> Applied<Q> {
        match self {
            Self::Stopped => Applied::Stopped,
            Self::InterfaceCreated => Applied::InterfaceCreated,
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
            Self::InterfaceCreated => Applied::InterfaceCreated,
            Self::Started { plan, tx_power } => Applied::Started {
                plan,
                tx_power: *tx_power,
            },
        }
    }

    /// The record with the TX power of a running band set to `level`. A band radiod has not
    /// started has no TX power of its own to record: the planner sets a level outside a start
    /// only on a band that runs.
    fn with_tx_power(self, level: TxLevel) -> Self {
        match self {
            Self::Started { plan, tx_power: _ } => Self::Started {
                plan,
                tx_power: Some(level),
            },
            Self::Stopped => Self::Stopped,
            Self::InterfaceCreated => Self::InterfaceCreated,
        }
    }
}

/// radiod's record while it takes in one run's actions, in their order. A TX power set before a
/// start (ADR-193) is carried by the start that follows into the record: the band starts at that
/// level. If the start does not run, the record stays as it was before the level: a band is set
/// its level again before every start (ADR-193 item 2), so a level on a band radiod has not
/// started is never relied on.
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
    /// The record after `action` ran. A regdomain is read back, so its action leaves no record.
    fn after(self, action: BandAction<P>) -> Self {
        match action {
            BandAction::Stop { reason: _ } => Self::Applied(Applied::Stopped),
            // Before the TX power and the start, which take the interface from here.
            BandAction::CreateInterface { reason: _ } => Self::Applied(Applied::InterfaceCreated),
            BandAction::SetRegdomain {
                regdomain: _,
                reason: _,
            } => self,
            BandAction::SetTxPower { power, reason } => match reason {
                TxPowerReason::BeforeStart => Self::BeforeStart {
                    record: self.into_record(),
                    level: power.level(),
                },
                TxPowerReason::NotSet | TxPowerReason::ReadBack(_) | TxPowerReason::Recorded(_) => {
                    Self::Applied(self.into_record().with_tx_power(power.level()))
                }
            },
            BandAction::Start { plan, reason: _ } => {
                let tx_power = match self {
                    Self::Applied(_) => None,
                    Self::BeforeStart { record: _, level } => Some(level),
                };
                Self::Applied(Applied::Started { plan, tx_power })
            }
        }
    }

    /// The record once the run's actions are in, without a level set for a start that did not
    /// run.
    fn into_record(self) -> Applied<P> {
        match self {
            Self::Applied(record) | Self::BeforeStart { record, level: _ } => record,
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

    /// Records the actions that ran, in their order.
    fn record(&mut self, done: impl IntoIterator<Item = BandAction<P>>) {
        let record = std::mem::replace(&mut self.applied, Applied::Stopped);
        self.applied = done
            .into_iter()
            .fold(Recording::Applied(record), Recording::after)
            .into_record();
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

    /// Records the actions that ran on each band, in their order: only a run's report
    /// ([`Ran`](crate::Ran)) has them.
    pub(crate) fn record(
        &mut self,
        mesh24: impl IntoIterator<Item = BandAction<Mesh24Plan>>,
        mesh5: impl IntoIterator<Item = BandAction<Mesh5Plan>>,
    ) {
        self.mesh24.record(mesh24);
        self.mesh5.record(mesh5);
    }
}

#[cfg(test)]
mod tests;
