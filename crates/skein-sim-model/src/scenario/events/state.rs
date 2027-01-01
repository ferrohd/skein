// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What each change does in each state: a node's power, a gateway's uplink, an EUD's link and a
//! link on a band. A change that cannot happen in a state has no next state.

use std::fmt;

use super::{EudChange, LinkChange, PowerChange, UplinkChange};
use crate::scenario::model::EudLink;

/// A node's power during a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Power {
    /// Running.
    Running,
    /// Shut down.
    Down,
    /// Crashed.
    Crashed,
}

impl fmt::Display for Power {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Running => "running",
            Self::Down => "down",
            Self::Crashed => "crashed",
        })
    }
}

impl Power {
    /// The state after `change`; `None` when the change cannot happen in this state.
    #[must_use]
    pub(crate) const fn after(self, change: PowerChange) -> Option<Self> {
        match (self, change) {
            (Self::Running, PowerChange::Down) => Some(Self::Down),
            (Self::Running, PowerChange::Crash) => Some(Self::Crashed),
            (Self::Running, PowerChange::Reboot)
            | (Self::Down | Self::Crashed, PowerChange::Up) => Some(Self::Running),
            (Self::Running, PowerChange::Up)
            | (
                Self::Down | Self::Crashed,
                PowerChange::Down | PowerChange::Crash | PowerChange::Reboot,
            ) => None,
        }
    }
}

/// A gateway's WAN during a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Uplink {
    /// Working.
    Up,
    /// No carrier.
    Down,
    /// Carrier, but the ping targets fail.
    Unreachable,
}

impl fmt::Display for Uplink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Up => "up",
            Self::Down => "down",
            Self::Unreachable => "unreachable",
        })
    }
}

impl Uplink {
    /// The state after `change`; `None` when the change cannot happen in this state.
    #[must_use]
    pub(crate) const fn after(self, change: UplinkChange) -> Option<Self> {
        match (self, change) {
            (Self::Up | Self::Unreachable, UplinkChange::Down) => Some(Self::Down),
            (Self::Up, UplinkChange::Unreachable) => Some(Self::Unreachable),
            (Self::Down | Self::Unreachable, UplinkChange::Up) => Some(Self::Up),
            (Self::Up, UplinkChange::Up)
            | (Self::Down, UplinkChange::Down | UplinkChange::Unreachable)
            | (Self::Unreachable, UplinkChange::Unreachable) => None,
        }
    }
}

impl EudLink {
    /// The state after `change`; `None` when the change cannot happen in this state.
    #[must_use]
    pub(crate) const fn after(self, change: EudChange) -> Option<Self> {
        match (self, change) {
            (Self::Detached, EudChange::Attach) => Some(Self::Attached),
            (Self::Attached, EudChange::Detach) => Some(Self::Detached),
            (Self::Attached, EudChange::Attach) | (Self::Detached, EudChange::Detach) => None,
        }
    }
}

/// A link on a band during a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LinkState {
    /// As propagation gives it.
    Normal,
    /// Cut.
    Cut,
    /// Degraded.
    Degraded,
    /// Gray (ADR-204).
    Gray,
}

impl fmt::Display for LinkState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Normal => "neither cut, degraded nor gray",
            Self::Cut => "cut",
            Self::Degraded => "degraded",
            Self::Gray => "gray",
        })
    }
}

impl LinkState {
    /// The state after `change`; `None` when the change cannot happen in this state. A gray link
    /// can die (cut), and its restore leaves it as propagation gives it; a cut or degraded link
    /// turns gray only once restored, and a gray one is not degraded (ADR-204).
    #[must_use]
    pub(crate) const fn after(self, change: LinkChange) -> Option<Self> {
        match (self, change) {
            (Self::Normal | Self::Degraded | Self::Gray, LinkChange::Cut) => Some(Self::Cut),
            (Self::Normal | Self::Degraded, LinkChange::Degrade(_)) => Some(Self::Degraded),
            (Self::Normal, LinkChange::Gray) => Some(Self::Gray),
            (Self::Cut | Self::Degraded | Self::Gray, LinkChange::Restore) => Some(Self::Normal),
            (Self::Cut, LinkChange::Cut | LinkChange::Degrade(_) | LinkChange::Gray)
            | (Self::Degraded, LinkChange::Gray)
            | (Self::Gray, LinkChange::Degrade(_) | LinkChange::Gray)
            | (Self::Normal, LinkChange::Restore) => None,
        }
    }
}
