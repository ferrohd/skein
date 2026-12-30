// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of skein-sim's units: each named as systemd names it.

use rstest::rstest;
use skein_common::testing::node_id;

use super::*;
use crate::testbed::systemd::testing::unit_name;

#[rstest]
#[case::wmediumd(Unit::Wmediumd, "wmediumd.service")]
#[case::a_container(Unit::Container(node_id(7)), "container@skein-7.service")]
#[case::the_last_container(Unit::Container(node_id(254)), "container@skein-254.service")]
fn units_are_named_as_systemd_names_them(#[case] unit: Unit, #[case] name: &str) {
    assert_eq!(unit.to_string(), name);
    assert_eq!(UnitName::from(unit), unit_name(name));
}

#[test]
fn every_unit_has_a_unit_name() {
    // `UnitName::from` panics on a name systemd would refuse: wmediumd and every node's container.
    for unit in std::iter::once(Unit::Wmediumd).chain(NodeId::all().map(Unit::Container)) {
        assert_eq!(UnitName::from(unit).as_str(), unit.to_string());
    }
}
