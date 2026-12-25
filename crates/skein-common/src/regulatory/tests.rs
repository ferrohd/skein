// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the profile parser on the real `profiles.json` written by Nix. The fixture is kept
//! equal to the file Nix generates by the flake check `rust-fixtures`, so a schema change on
//! either side fails CI.

use std::num::NonZeroU64;
use std::time::Duration;

use serde_json::{Value, json};
use strum::VariantArray;

use super::*;
use crate::fixtures::PROFILES_JSON;
use crate::name::assert_text_forms;
use crate::units::Dbm;

fn fixture() -> Value {
    serde_json::from_str(PROFILES_JSON).expect("fixture is JSON")
}

/// The fixture with the value at `pointer` (JSON pointer) replaced.
fn with(pointer: &str, value: Value) -> Value {
    let mut file = fixture();
    *file
        .pointer_mut(pointer)
        .expect("pointer exists in the fixture") = value;
    file
}

/// The fixture with a new key `key` in the object at `parent`.
fn adding(parent: &str, key: &str, value: Value) -> Value {
    let mut file = fixture();
    file.pointer_mut(parent)
        .and_then(Value::as_object_mut)
        .expect("parent is an object")
        .insert(key.to_owned(), value);
    file
}

/// The fixture with the key at `pointer` removed.
fn without(pointer: &str) -> Value {
    let mut file = fixture();
    let (parent, key) = pointer.rsplit_once('/').expect("pointer has a parent");
    file.pointer_mut(parent)
        .and_then(Value::as_object_mut)
        .expect("parent is an object")
        .remove(key)
        .expect("key exists");
    file
}

fn parse(file: &Value) -> Result<ShippedProfiles, ProfileFileError> {
    ShippedProfiles::from_json(&file.to_string())
}

fn etsi(shipped: &ShippedProfiles) -> &Profile {
    shipped.get(ProfileName::Etsi).expect("etsi is shipped")
}

// Expected values are the ones written in 05 §2.1 and §3, not taken from the Nix data.
#[test]
fn shipped_etsi_has_the_values_of_the_plan() {
    let shipped = ShippedProfiles::from_json(PROFILES_JSON).expect("the shipped profiles parse");
    let p = etsi(&shipped);

    assert_eq!(p.regdomain().as_str(), "IT");
    assert_eq!(p.regdb(), Regdb::Upstream);
    assert_eq!(p.security(), LinkSecurity::Sae);
    assert_eq!(p.callsign_id(), CallsignId::NotRequired);
    assert_eq!(p.encrypted_traffic(), EncryptedTraffic::Silent);
    assert_eq!(p.gateway(), Gateway::Allowed);

    assert_eq!(p.mesh24().channel().number(), 1);
    assert_eq!(p.mesh24().block(), FreqRange::mhz(2402, 2442));
    assert_eq!(p.mesh24().channel().centre(), Khz::from_mhz(2412));
    assert_eq!(p.mesh24().limits().max_eirp(), Some(Dbm::from_whole(20)));
    assert_eq!(p.mesh24().limits().max_conducted(), None);
    assert_eq!(p.mesh24().limits().dfs(), Dfs::Off);

    let pairs: Vec<String> = p
        .mesh5()
        .pairs()
        .iter()
        .map(|pair| pair.to_string())
        .collect();
    assert_eq!(pairs, ["100+104", "108+112", "132+136"]);
    assert_eq!(p.mesh5().selection(), ChannelSelection::MeshIdHash);
    assert_eq!(p.mesh5().limits().max_eirp(), Some(Dbm::from_whole(27)));
    assert_eq!(
        p.mesh5().limits().dfs(),
        Dfs::On {
            cac: Duration::from_secs(60)
        }
    );

    assert!(p.mountings().allows(Mounting::Ground, Band::Mesh24));
    assert!(p.mountings().allows(Mounting::Ground, Band::Mesh5));
    assert!(p.mountings().allows(Mounting::Uas, Band::Mesh24));
    assert!(!p.mountings().allows(Mounting::Uas, Band::Mesh5));

    let link = p.link();
    assert_eq!(
        link.beacon_interval().as_duration(),
        Duration::from_micros(204_800)
    );
    let rates: Vec<u64> = link.basic_rates_mbps().iter().map(|r| r.get()).collect();
    assert_eq!(rates, [6, 12, 24]);
    assert_eq!(link.mcast_rate_mbps().get(), 24);
    let threshold = |band| link.rssi_threshold(band);
    assert_eq!(
        (threshold(Band::Mesh24).dbm(), threshold(Band::Mesh5).dbm()),
        (-80, -82)
    );
    assert_eq!(threshold(Band::Mesh5).power(), Dbm::from_whole(-82));
    assert_eq!(threshold(Band::Mesh24).to_string(), "-80 dBm");
    assert_eq!(
        link.distance_m(Band::Mesh24),
        NonZeroU64::new(5000).expect("non-zero")
    );
    assert_eq!(
        link.distance_m(Band::Mesh5),
        NonZeroU64::new(3000).expect("non-zero")
    );
    assert_eq!(link.max_peer_links().get(), 16);
    assert_eq!(link.plink_timeouts(), Duration::from_millis(255));
    assert_eq!(link.max_inactivity(), Duration::from_secs(30));

    assert_eq!(p.batman().orig_interval(), Duration::from_secs(1));
    assert_eq!(
        p.batman().elp_interval(Band::Mesh24),
        Duration::from_secs(1)
    );
    assert_eq!(p.batman().elp_interval(Band::Mesh5), Duration::from_secs(1));
    assert_eq!(p.gossip_interval(), Duration::from_secs(10));
}

#[test]
fn the_shipped_set_is_closed() {
    let shipped = ShippedProfiles::from_json(PROFILES_JSON).expect("the shipped profiles parse");
    assert_eq!(
        shipped.iter().map(|(name, _)| name).collect::<Vec<_>>(),
        [ProfileName::Etsi]
    );
    assert!(shipped.get(ProfileName::Fcc).is_none());

    let mut file = fixture();
    file["fcc"] = file["etsi"].clone();
    assert!(parse(&file).is_err(), "fcc is not shipped in v1");
}

#[test]
fn malformed_structure_is_rejected() {
    let cases = [
        (
            "unknown key",
            adding("/etsi/bands/mesh5", "extra", json!(1)),
        ),
        (
            "missing nullable key",
            without("/etsi/bands/mesh5/maxEirpDbm"),
        ),
        ("missing required key", without("/etsi/regdb")),
        ("width 20", with("/etsi/bands/mesh5/widthMHz", json!(20))),
        (
            "fixed selection",
            with("/etsi/bands/mesh5/channelSelection", json!("fixed")),
        ),
        ("lowercase regdomain", with("/etsi/regdomain", json!("it"))),
        ("unknown regdb", with("/etsi/regdb", json!("custom"))),
        (
            "pair of three",
            with("/etsi/bands/mesh5/allowedPairs", json!([[100, 104, 108]])),
        ),
        (
            "not a 40 MHz pair",
            with("/etsi/bands/mesh5/allowedPairs", json!([[104, 108]])),
        ),
        (
            "no pairs",
            with("/etsi/bands/mesh5/allowedPairs", json!([])),
        ),
        (
            "duplicate pair",
            with(
                "/etsi/bands/mesh5/allowedPairs",
                json!([[100, 104], [100, 104]]),
            ),
        ),
        (
            "2.4 GHz channel 14",
            with("/etsi/bands/mesh24/channel", json!(14)),
        ),
        (
            "5 GHz channel 201",
            with("/etsi/bands/mesh5/allowedPairs", json!([[201, 205]])),
        ),
        (
            "fractional CAC",
            with("/etsi/bands/mesh5/cacS", json!(60.5)),
        ),
        ("negative CAC", with("/etsi/bands/mesh5/cacS", json!(-1))),
        (
            "zero beacon interval",
            with("/etsi/mesh/beaconIntTU", json!(0)),
        ),
        (
            "string EIRP",
            with("/etsi/bands/mesh5/maxEirpDbm", json!("27")),
        ),
        // Nix: nonEmptyListOf; wpa_supplicant would fall back to rates of its own.
        (
            "no basic rates",
            with("/etsi/mesh/basicRatesMbps", json!([])),
        ),
        // Nix: types.int; the node writes whole dBm (04 §4.1).
        (
            "fractional RSSI threshold",
            with("/etsi/mesh/rssiThresholdDbm/mesh5", json!(-82.5)),
        ),
    ];
    for (what, file) in cases {
        assert!(parse(&file).is_err(), "{what} must be rejected");
    }
}

#[test]
fn allowed_pairs_are_kept_in_canonical_order() {
    let file = with(
        "/etsi/bands/mesh5/allowedPairs",
        json!([[132, 136], [100, 104], [108, 112]]),
    );
    let shipped = parse(&file).expect("parses");
    let pairs: Vec<String> = etsi(&shipped)
        .mesh5()
        .pairs()
        .iter()
        .map(|p| p.to_string())
        .collect();
    assert_eq!(
        pairs,
        ["100+104", "108+112", "132+136"],
        "sorted by primary channel (ADR-078)"
    );
    let duplicate = with(
        "/etsi/bands/mesh5/allowedPairs",
        json!([[108, 112], [100, 104], [108, 112]]),
    );
    assert!(
        parse(&duplicate).is_err(),
        "duplicates are found wherever they are listed"
    );
}

#[test]
fn optional_values_follow_the_nix_types() {
    // maxConductedDbm has a Nix default (null), so the key may be missing.
    let file = without("/etsi/bands/mesh24/maxConductedDbm");
    assert_eq!(
        etsi(&parse(&file).expect("parses"))
            .mesh24()
            .limits()
            .max_conducted(),
        None
    );

    // maxEirpDbm may be null (L5 profiles have no EIRP rule on some bands).
    let file = with("/etsi/bands/mesh5/maxEirpDbm", Value::Null);
    assert_eq!(
        etsi(&parse(&file).expect("parses"))
            .mesh5()
            .limits()
            .max_eirp(),
        None
    );
}

#[test]
fn regulatory_policy_is_not_applied_at_runtime() {
    // Nix rejects these at build time (05 §4 A2, A3); the parser only checks structure.
    let file = with("/etsi/bands/mesh5/maxEirpDbm", json!(30));
    assert!(parse(&file).is_ok());
    let file = with("/etsi/bands/mesh5/allowedPairs", json!([[116, 120]]));
    assert!(parse(&file).is_ok());
}

#[test]
fn unreadable_files_get_a_stable_kind() {
    let kind = |text: &str| {
        ShippedProfiles::from_json(text)
            .map(|_| ())
            .map_err(|e| e.kind())
    };
    assert_eq!(kind("{"), Err("profile-file-eof"));
    assert_eq!(kind("{]"), Err("profile-file-syntax"));
    assert_eq!(kind("{}"), Err("profile-file-data"));
}

/// Position of each variant in `VARIANTS`. The exhaustive match stops compiling when a variant is
/// added, so this test and its table of text forms must name it.
fn profile_name_index(name: ProfileName) -> usize {
    match name {
        ProfileName::Etsi => 0,
        ProfileName::Fcc => 1,
        ProfileName::HamUs => 2,
    }
}

fn regdb_index(regdb: Regdb) -> usize {
    match regdb {
        Regdb::Upstream => 0,
        Regdb::SkeinHam => 1,
    }
}

fn channel_selection_index(selection: ChannelSelection) -> usize {
    match selection {
        ChannelSelection::MeshIdHash => 0,
    }
}

fn band_index(band: Band) -> usize {
    match band {
        Band::Mesh24 => 0,
        Band::Mesh5 => 1,
    }
}

#[test]
fn every_text_enum_round_trips_through_its_names() {
    for (i, &name) in ProfileName::VARIANTS.iter().enumerate() {
        assert_eq!(profile_name_index(name), i, "ProfileName::VARIANTS order");
        let parsed = serde_json::from_value::<ProfileName>(json!(name.to_string())).ok();
        assert_eq!(parsed, Some(name), "{name}");
    }
    assert_text_forms::<ProfileName>(&["etsi", "fcc", "ham-us"]);
    for (i, &regdb) in Regdb::VARIANTS.iter().enumerate() {
        assert_eq!(regdb_index(regdb), i, "Regdb::VARIANTS order");
        let parsed = serde_json::from_value::<Regdb>(json!(regdb.to_string())).ok();
        assert_eq!(parsed, Some(regdb), "{regdb}");
    }
    assert_text_forms::<Regdb>(&["upstream", "skein-ham"]);
    for (i, &selection) in ChannelSelection::VARIANTS.iter().enumerate() {
        assert_eq!(
            channel_selection_index(selection),
            i,
            "ChannelSelection::VARIANTS order"
        );
        let parsed = serde_json::from_value::<ChannelSelection>(json!(selection.to_string())).ok();
        assert_eq!(parsed, Some(selection), "{selection}");
    }
    assert_text_forms::<ChannelSelection>(&["hash(meshId)"]);
    for (i, &band) in Band::VARIANTS.iter().enumerate() {
        assert_eq!(band_index(band), i, "Band::VARIANTS order");
    }
    assert_text_forms::<Band>(&["mesh24", "mesh5"]);
}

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
    for missing_or_extra in [
        json!({ "mesh24": 1 }),
        json!({ "mesh24": 1, "mesh5": 2, "mesh6": 3 }),
    ] {
        assert!(
            serde_json::from_value::<PerBand<u8>>(missing_or_extra.clone()).is_err(),
            "{missing_or_extra}"
        );
    }
    assert_eq!(
        serde_json::from_value::<Band>(json!("mesh5")).ok(),
        Some(Band::Mesh5)
    );
    assert!(serde_json::from_value::<Band>(json!("mesh6")).is_err());
}

#[test]
fn names_outside_the_lists_are_rejected() {
    assert!("ETSI".parse::<ProfileName>().is_err());
    assert!("custom".parse::<Regdb>().is_err());
    assert!("hash".parse::<ChannelSelection>().is_err());
    assert!("mesh6".parse::<Band>().is_err());
}
