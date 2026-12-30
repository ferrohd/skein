// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a value per band, and of the text forms of a channel's width and a peer link's state.
//! The text forms of `Band` and `Mounting` are tested with the profiles' and the configuration's.

use rstest::rstest;
use serde_json::{Value, json};

use super::*;
use crate::name::assert_text_forms;

#[test]
fn a_value_per_band_is_total_and_keyed_by_band() {
    let names = PerBand::from_fn(|band| band.to_string());
    assert_eq!(names[Band::Mesh24], "mesh24");
    assert_eq!(names.get(Band::Mesh5), "mesh5");
    let lengths = names.clone().map(|name| name.len());
    assert_eq!(lengths, PerBand::new(6, 5));
    let listed: Vec<(Band, usize)> = lengths.iter().map(|(band, &n)| (band, n)).collect();
    assert_eq!(
        listed,
        [(Band::Mesh24, 6), (Band::Mesh5, 5)],
        "VARIANTS order"
    );
    let parsed: PerBand<u8> =
        serde_json::from_value(json!({ "mesh24": 1, "mesh5": 2 })).expect("both bands");
    assert_eq!(parsed, PerBand::new(1, 2));
    assert_eq!(
        serde_json::from_value::<Band>(json!("mesh5")).ok(),
        Some(Band::Mesh5)
    );
    assert!(serde_json::from_value::<Band>(json!("mesh6")).is_err());
}

#[rstest]
#[case::a_missing_band(json!({ "mesh24": 1 }))]
#[case::an_extra_band(json!({ "mesh24": 1, "mesh5": 2, "mesh6": 3 }))]
fn a_value_per_band_has_every_band_and_no_other(#[case] missing_or_extra: Value) {
    assert!(serde_json::from_value::<PerBand<u8>>(missing_or_extra).is_err());
}

#[test]
fn every_width_is_read_by_its_mhz_or_name_and_written_with_it() {
    assert_text_forms::<Width>(&[
        "20-noht", "20", "40", "80", "80+80", "160", "5", "10", "1", "2", "4", "8", "16", "320",
    ]);
}

#[test]
fn every_peer_link_state_is_read_by_its_iw_name_and_written_with_it() {
    assert_text_forms::<PeerLink>(&[
        "LISTEN", "OPN_SNT", "OPN_RCVD", "CNF_RCVD", "ESTAB", "HOLDING", "BLOCKED",
    ]);
}
