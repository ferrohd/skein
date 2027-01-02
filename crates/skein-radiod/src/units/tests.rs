// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

use std::collections::BTreeMap;

use strum::VariantArray;

use super::*;

/// `tests/fixtures/supplicant-units.json`: each band's unit as `radios.nix` names it
/// (`skein.radios.supplicantUnits`, `nix/checks/rust-fixtures/fixtures.nix`).
fn fixture() -> BTreeMap<String, String> {
    serde_json::from_str(include_str!("../../tests/fixtures/supplicant-units.json"))
        .expect("the fixture")
}

/// skein-systemd's own reading of a state is the oracle: the core's unit may run exactly where
/// systemd's processes may (ADR-196 item 4), and a stopped one is the stop it was.
#[test]
fn a_units_state_may_run_exactly_where_systemd_says_its_processes_may() {
    for &state in ActiveState::VARIANTS {
        let expected = match (state.is_running(), state) {
            (true, _) => UnitState::Running,
            (false, ActiveState::Failed) => UnitState::Failed,
            (false, _) => UnitState::Inactive,
        };
        assert_eq!(unit_state(state), expected, "{state}");
    }
}

/// Each band's unit is the one `radios.nix` declares for it (03 §5, ADR-186 item 1), and it
/// declares one for every band.
#[test]
fn each_band_reads_the_unit_radios_nix_names_for_it() {
    let units = Supplicants::new();
    let names: BTreeMap<String, String> = Band::VARIANTS
        .iter()
        .map(|&band| (band.to_string(), units.unit(band).as_str().to_owned()))
        .collect();
    assert_eq!(names, fixture());
}
