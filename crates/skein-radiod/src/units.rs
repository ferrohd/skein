// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The bands' `wpa_supplicant@` units as the core reads them (ADR-196 item 4, ADR-186 item 1): the
//! port the shell reads their state through, its implementation on skein-systemd, and what a
//! state means to the core.

use std::future::Future;

use skein_common::radio::{Band, PerBand};
use skein_radio_core::UnitState;
use skein_systemd::{ActiveState, Systemd, SystemdError, UnitName};

/// The units' template, whose instance is the band's interface (`-i %i`), named by the band's text
/// form: `wpa_supplicant@mesh24.service` and `wpa_supplicant@mesh5.service` (03 §5, ADR-186 item
/// 1). `radios.nix` declares it; radiod's test holds the two to the same name through the fixture
/// `tests/fixtures/supplicant-units.json` (`checks.rust-fixtures`).
const TEMPLATE: &str = "wpa_supplicant@";

/// Each band's `wpa_supplicant@` unit.
#[derive(Debug)]
pub(crate) struct Supplicants(PerBand<UnitName>);

impl Supplicants {
    /// The bands' units.
    #[expect(
        clippy::expect_used,
        reason = "a band's text form is lowercase ASCII letters and digits, which systemd.unit(5) \
                  allows in an instance name; the test over every band parses each"
    )]
    pub(crate) fn new() -> Self {
        let unit = |band: Band| {
            format!("{TEMPLATE}{band}.service")
                .parse::<UnitName>()
                .expect("a band's unit is a unit name")
        };
        Self(PerBand::new(unit(Band::Mesh24), unit(Band::Mesh5)))
    }

    /// `band`'s unit.
    pub(crate) fn unit(&self, band: Band) -> &UnitName {
        &self.0[band]
    }
}

/// What the shell reads the units' state through (AGENTS.md *External systems behind ports*):
/// skein-systemd's connection, each read within its bound (ADR-208), or a test's fake.
pub(crate) trait UnitStates {
    /// The state of `unit`.
    fn state(
        &self,
        unit: &UnitName,
    ) -> impl Future<Output = Result<ActiveState, SystemdError>> + Send;
}

impl UnitStates for Systemd {
    fn state(
        &self,
        unit: &UnitName,
    ) -> impl Future<Output = Result<ActiveState, SystemdError>> + Send {
        Self::state(self, unit)
    }
}

/// A unit's `ActiveState` as the core needs it (ADR-196 item 4): stopped, `inactive` or `failed`,
/// or any other state, whose processes may run.
pub(crate) const fn unit_state(state: ActiveState) -> UnitState {
    match state {
        ActiveState::Inactive => UnitState::Inactive,
        ActiveState::Failed => UnitState::Failed,
        ActiveState::Active
        | ActiveState::Reloading
        | ActiveState::Activating
        | ActiveState::Deactivating
        | ActiveState::Maintenance
        | ActiveState::Refreshing => UnitState::Running,
    }
}

#[cfg(test)]
mod tests;
