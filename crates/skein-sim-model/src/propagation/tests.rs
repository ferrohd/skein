// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the propagation models: the placeholders and the models' names.

use super::*;

#[test]
fn the_placeholders_are_those_of_08_section_2_2() {
    let expected = [(Band::Mesh24, 3.0, 6.0), (Band::Mesh5, 3.3, 8.0)];
    for (band, exponent, shadowing) in expected {
        let Propagation::LogNormalShadowing {
            exponent: e,
            shadowing: s,
        } = Propagation::placeholder(band);
        assert_eq!((e.get(), s.get()), (exponent, shadowing), "{band:?}");
    }
}

#[test]
fn a_propagation_model_is_named_as_in_a_scenario() {
    skein_common::name::assert_text_forms::<PropagationModel>(&["log_normal_shadowing"]);
}
