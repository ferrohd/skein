// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the propagation models: the placeholders and the models' names.

use rstest::rstest;

use super::*;

#[rstest]
#[case::mesh24(Band::Mesh24, 3.0, 6.0)]
#[case::mesh5(Band::Mesh5, 3.3, 8.0)]
fn the_placeholders_are_those_of_08_section_2_2(
    #[case] band: Band,
    #[case] exponent: f64,
    #[case] shadowing: f64,
) {
    let Propagation::LogNormalShadowing {
        exponent: e,
        shadowing: s,
    } = Propagation::placeholder(band);
    assert_eq!((e.get(), s.get()), (exponent, shadowing));
}

#[test]
fn a_propagation_model_is_named_as_in_a_scenario() {
    skein_common::testing::assert_text_forms::<PropagationModel>(&["log_normal_shadowing"]);
}
