// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the profile parser on the real `profiles.json` written by Nix. The fixture is kept
//! equal to the file Nix generates by the flake check `rust-fixtures`, so a schema change on
//! either side fails CI.

use std::time::Duration;

use proptest::prelude::*;
use rstest::rstest;
use serde_json::{Value, json};
use skein_common::error::ErrorChain;
use skein_common::radio::{Band, Channel5, Khz, Mounting, Pair40, ProfileName};
use skein_common::testing::{assert_text_forms, freq_range};
use skein_common::units::Dbm;
use strum::VariantArray;

use super::*;
use crate::fixtures::PROFILES_JSON;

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

/// Asserts that `file` is refused with an error whose message, with its sources, contains
/// `refusal`: the refusal its fixture is there to trigger, not just any.
#[track_caller]
fn assert_refused(file: &Value, refusal: &str) {
    let error = parse(file).expect_err("the file is refused");
    let message = ErrorChain(&error).to_string();
    assert!(
        message.contains(refusal),
        "{message:?} does not say {refusal:?}"
    );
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
    assert_eq!(p.mesh24().block(), freq_range(2402, 2442));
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

    let band_use = |mounting, band| p.mountings().band_use(mounting, band);
    assert_eq!(band_use(Mounting::Ground, Band::Mesh24), BandUse::Allowed);
    assert_eq!(band_use(Mounting::Ground, Band::Mesh5), BandUse::Allowed);
    assert_eq!(band_use(Mounting::Uas, Band::Mesh24), BandUse::Allowed);
    assert_eq!(band_use(Mounting::Uas, Band::Mesh5), BandUse::Forbidden);

    let link = p.link();
    assert_eq!(
        link.beacon_interval().as_duration(),
        Duration::from_micros(204_800)
    );
    let rates: Vec<u64> = link.basic_rates().iter().map(|r| r.get().get()).collect();
    assert_eq!(rates, [6, 12, 24]);
    assert_eq!(link.mcast_rate().get().get(), 24);
    let threshold = |band| link.rssi_threshold(band);
    assert_eq!(
        (threshold(Band::Mesh24).dbm(), threshold(Band::Mesh5).dbm()),
        (-80, -82)
    );
    assert_eq!(threshold(Band::Mesh5).power(), Dbm::from_whole(-82));
    assert_eq!(threshold(Band::Mesh24).to_string(), "-80 dBm");
    let metres = skein_common::testing::metres;
    assert_eq!(link.distance(Band::Mesh24), metres(5000));
    assert_eq!(link.distance(Band::Mesh5), metres(3000));
    // 04 §4.1's 5000 m, the longer, gives class 12 (ADR-210).
    assert_eq!(link.coverage_class().get(), 12);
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

/// ADR-055: each entry of a mounting's table is the band's use, whatever the entry and the others.
#[rstest]
fn a_mountings_entry_is_its_bands_use(
    #[values(Mounting::Ground, Mounting::Uas)] mounting: Mounting,
    #[values(Band::Mesh24, Band::Mesh5)] band: Band,
    #[values((false, BandUse::Forbidden), (true, BandUse::Allowed))] entry: (bool, BandUse),
) {
    let (allowed, band_use) = entry;
    let file = with(
        &format!("/etsi/mountings/{mounting}/{band}"),
        json!(allowed),
    );
    let shipped = parse(&file).expect("an entry of either value parses");
    assert_eq!(
        etsi(&shipped).mountings().band_use(mounting, band),
        band_use
    );
}

/// A band's limits, as `band`'s data of `profile` has them.
fn limits_of(profile: &Profile, band: Band) -> BandLimits {
    match band {
        Band::Mesh24 => profile.mesh24().limits(),
        Band::Mesh5 => profile.mesh5().limits(),
    }
}

/// The fixture with `band`'s `dfs` and `cacS` set.
fn with_dfs(band: Band, dfs: bool, cac_s: u64) -> Value {
    let mut file = with(&format!("/etsi/bands/{band}/dfs"), json!(dfs));
    *file
        .pointer_mut(&format!("/etsi/bands/{band}/cacS"))
        .expect("cacS is in the fixture") = json!(cac_s);
    file
}

/// 05 §2.1: `cacS` is the check's length with DFS on and counts for nothing without it. ADR-076:
/// what Nix's type allows is read, a zero CAC with DFS on too (A2 is Nix's check), up to Nix's
/// largest integer and past it to the parse's.
#[rstest]
#[case::off(false, 0, Dfs::Off)]
#[case::off_with_a_cac(false, 60, Dfs::Off)]
#[case::on_with_a_zero_cac(true, 0, Dfs::On { cac: Duration::ZERO })]
#[case::on(true, 60, Dfs::On { cac: Duration::from_secs(60) })]
// Nix's largest integer: `types.ints.unsigned` is its signed 64-bit int, at least 0.
#[case::on_with_the_longest_cac_nix_writes(
    true,
    i64::MAX.unsigned_abs(),
    Dfs::On { cac: Duration::from_secs(i64::MAX.unsigned_abs()) }
)]
#[case::on_with_the_longest_cac_the_parse_takes(
    true,
    u64::MAX,
    Dfs::On { cac: Duration::from_secs(u64::MAX) }
)]
fn a_bands_dfs_is_off_or_on_with_its_cac(
    #[case] dfs: bool,
    #[case] cac_s: u64,
    #[case] expected: Dfs,
    #[values(Band::Mesh24, Band::Mesh5)] band: Band,
) {
    let shipped = parse(&with_dfs(band, dfs, cac_s)).expect("the DFS data parses");
    assert_eq!(limits_of(etsi(&shipped), band).dfs(), expected);
}

proptest! {
    /// ADR-076: no `dfs` and `cacS` Nix's type allows is refused at run time, and the CAC is kept
    /// to the second with DFS on.
    #[test]
    fn every_dfs_and_cac_nix_allows_is_read(
        dfs in any::<bool>(),
        cac_s in 0..=i64::MAX.unsigned_abs(),
    ) {
        for &band in Band::VARIANTS {
            let shipped = parse(&with_dfs(band, dfs, cac_s)).expect("DFS data Nix allows parses");
            let read = limits_of(etsi(&shipped), band).dfs();
            prop_assert_eq!(read == Dfs::Off, !dfs, "{}", band);
            if let Dfs::On { cac } = read {
                prop_assert_eq!(cac.as_secs(), cac_s, "{}", band);
            }
        }
    }
}

/// The fixture with the bands' `distanceM` set.
fn with_distances(mesh24: u64, mesh5: u64) -> Value {
    let mut file = with("/etsi/mesh/distanceM/mesh24", json!(mesh24));
    *file
        .pointer_mut("/etsi/mesh/distanceM/mesh5")
        .expect("distanceM.mesh5 is in the fixture") = json!(mesh5);
    file
}

/// 04 §4.2, ADR-063, ADR-210: the node's coverage class is the longer band distance's, as `iw phy
/// set distance` computes it, whichever band it is; past class 255, which A18 refuses at build
/// time, the largest class, and the profile data still parses (ADR-076).
#[rstest]
#[case::the_plans_distances(5000, 3000, 12)]
#[case::the_longer_on_mesh5(3000, 5000, 12)]
#[case::one_metre(1, 1, 1)]
#[case::one_class_exactly(450, 450, 1)]
#[case::just_past_one_class(450, 451, 2)]
#[case::the_longest_a18_allows(114_750, 1, 255)]
#[case::past_what_a18_allows(1, 114_751, 255)]
#[case::the_longest_nix_writes(i64::MAX.unsigned_abs(), 1, 255)]
fn the_coverage_class_is_the_longer_distances(
    #[case] mesh24: u64,
    #[case] mesh5: u64,
    #[case] class: u8,
) {
    let shipped = parse(&with_distances(mesh24, mesh5)).expect("the distances parse");
    assert_eq!(etsi(&shipped).link().coverage_class().get(), class);
}

proptest! {
    /// Within A18 (at most 114 750 m, 05 §4), the coverage class is iw's for the longer distance,
    /// `(d + 449) / 450` (iw 6.17 `phy.c:685`), and every distance Nix's type allows parses.
    #[test]
    fn the_coverage_class_within_a18_is_iws_for_the_longer_distance(
        mesh24 in 1..=114_750_u64,
        mesh5 in 1..=114_750_u64,
    ) {
        let shipped = parse(&with_distances(mesh24, mesh5)).expect("the distances parse");
        let longest = mesh24.max(mesh5);
        #[expect(
            clippy::manual_div_ceil,
            clippy::arithmetic_side_effects,
            reason = "iw's formula as iw writes it, an oracle apart from the code's div_ceil; \
                      at most 115 199 within A18"
        )]
        let class = u8::try_from((longest + 449) / 450).expect("class 255 at most within A18");
        prop_assert_eq!(etsi(&shipped).link().coverage_class().get(), class);
    }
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
    assert_refused(&file, "unknown field `fcc`");
}

#[rstest]
#[case::an_unknown_key(adding("/etsi/bands/mesh5", "extra", json!(1)), "unknown field `extra`")]
#[case::a_missing_nullable_key(
    without("/etsi/bands/mesh5/maxEirpDbm"),
    "missing field `maxEirpDbm`"
)]
#[case::a_missing_required_key(without("/etsi/regdb"), "missing field `regdb`")]
#[case::width_20(
    with("/etsi/bands/mesh5/widthMHz", json!(20)),
    "width must be 40 MHz, got 20"
)]
#[case::fixed_selection(
    with("/etsi/bands/mesh5/channelSelection", json!("fixed")),
    r#"unknown channel selection "fixed""#
)]
#[case::a_lowercase_regdomain(
    with("/etsi/regdomain", json!("it")),
    r#"regdomain must be two uppercase letters, got "it""#
)]
#[case::an_unknown_regdb(with("/etsi/regdb", json!("custom")), r#"unknown regdb "custom""#)]
// serde's refusal of a third element in a fixed-size array.
#[case::a_pair_of_three(
    with("/etsi/bands/mesh5/allowedPairs", json!([[100, 104, 108]])),
    "trailing characters"
)]
#[case::not_a_40_mhz_pair(
    with("/etsi/bands/mesh5/allowedPairs", json!([[104, 108]])),
    "104+108 is not a 40 MHz pair [n, n + 4] on the 802.11 raster"
)]
#[case::no_pairs(with("/etsi/bands/mesh5/allowedPairs", json!([])), "allowedPairs is empty")]
#[case::a_duplicate_pair(
    with("/etsi/bands/mesh5/allowedPairs", json!([[100, 104], [100, 104]])),
    "allowedPairs contains 100+104 twice"
)]
#[case::the_2_4_ghz_channel_14(
    with("/etsi/bands/mesh24/channel", json!(14)),
    "2.4 GHz channel 14 is outside 1–13"
)]
#[case::the_5_ghz_channel_201(
    with("/etsi/bands/mesh5/allowedPairs", json!([[201, 205]])),
    "5 GHz channel 201 is outside 1–200"
)]
#[case::a_fractional_cac(
    with("/etsi/bands/mesh5/cacS", json!(60.5)),
    "invalid type: floating point `60.5`, expected u64"
)]
#[case::a_negative_cac(
    with("/etsi/bands/mesh5/cacS", json!(-1)),
    "invalid value: integer `-1`, expected u64"
)]
#[case::a_zero_beacon_interval(
    with("/etsi/mesh/beaconIntTU", json!(0)),
    "invalid value: integer `0`, expected a nonzero u64"
)]
#[case::a_string_eirp(
    with("/etsi/bands/mesh5/maxEirpDbm", json!("27")),
    r#"invalid type: string "27", expected f64"#
)]
// Nix: nonEmptyListOf; wpa_supplicant would fall back to rates of its own.
#[case::no_basic_rates(
    with("/etsi/mesh/basicRatesMbps", json!([])),
    "invalid length 0, expected at least one element"
)]
// Nix: types.int; the node writes whole dBm (04 §4.1).
#[case::a_fractional_rssi_threshold(
    with("/etsi/mesh/rssiThresholdDbm/mesh5", json!(-82.5)),
    "invalid type: floating point `-82.5`, expected i32"
)]
fn malformed_structure_is_refused_for_what_its_fixture_breaks(
    #[case] file: Value,
    #[case] refusal: &str,
) {
    assert_refused(&file, refusal);
}

/// etsi's `mesh5` pairs once `file` is parsed, as the plan writes them (`100+104`).
#[track_caller]
fn etsi_pairs(file: &Value) -> Vec<String> {
    let shipped = parse(file).expect("parses");
    etsi(&shipped)
        .mesh5()
        .pairs()
        .iter()
        .map(|p| p.to_string())
        .collect()
}

#[test]
fn allowed_pairs_are_kept_in_canonical_order() {
    let file = with(
        "/etsi/bands/mesh5/allowedPairs",
        json!([[132, 136], [100, 104], [108, 112]]),
    );
    assert_eq!(
        etsi_pairs(&file),
        ["100+104", "108+112", "132+136"],
        "sorted by primary channel (ADR-078)"
    );
    // Duplicates are found wherever they are listed.
    let duplicate = with(
        "/etsi/bands/mesh5/allowedPairs",
        json!([[108, 112], [100, 104], [108, 112]]),
    );
    assert_refused(&duplicate, "allowedPairs contains 108+112 twice");
}

/// The minimal case of the order property test that shrinking reached with `pairs.sort_unstable()`
/// removed from `AllowedPairs::try_from` (#932). An example stays valid whatever the property
/// tests' strategies become; the seeds in `proptest-regressions/` do not.
#[test]
fn two_pairs_listed_high_first_are_kept_low_first() {
    let file = with(
        "/etsi/bands/mesh5/allowedPairs",
        json!([[173, 177], [149, 153]]),
    );
    assert_eq!(etsi_pairs(&file), ["149+153", "173+177"]);
}

/// The minimal case of the duplicate property test from the same mutation (#932): the two copies
/// are listed apart, and the check of neighbours finds them only once the list is sorted.
#[test]
fn a_pair_listed_twice_around_another_is_refused_for_that_pair() {
    let file = with(
        "/etsi/bands/mesh5/allowedPairs",
        json!([[165, 169], [173, 177], [165, 169]]),
    );
    assert_refused(&file, "allowedPairs contains 165+169 twice");
}

/// Every pair [`Pair40`] accepts, in canonical order: the type itself finds them, so the property
/// tests below draw from the raster it checks (05 §4 conventions), not from a copy of it.
fn every_pair() -> Vec<Pair40> {
    (1..=u8::MAX)
        .filter_map(|n| {
            let channels = [Channel5::new(n)?, Channel5::new(n.checked_add(4)?)?];
            Pair40::try_from(channels).ok()
        })
        .collect()
}

/// A non-empty set of distinct pairs, in canonical order.
fn distinct_pairs() -> impl Strategy<Value = Vec<Pair40>> {
    let every = every_pair();
    let most = every.len();
    prop::sample::subsequence(every, 1..=most)
}

proptest! {
    /// Whatever order the profile data lists a set of pairs in, they are the same canonical
    /// `AllowedPairs`, in ascending primary channel (ADR-078).
    #[test]
    fn every_order_of_a_set_of_pairs_gives_the_same_canonical_allowed_pairs(
        (canonical, listed) in distinct_pairs()
            .prop_flat_map(|pairs| (Just(pairs.clone()), Just(pairs).prop_shuffle())),
    ) {
        let allowed = AllowedPairs::try_from(listed).expect("distinct pairs are allowed");
        prop_assert_eq!(allowed.iter().collect::<Vec<_>>(), canonical);
    }

    /// A list that holds a pair twice is refused, naming that pair, wherever the two are listed.
    #[test]
    fn a_list_with_a_pair_twice_is_refused_for_that_pair(
        (repeated, listed) in distinct_pairs()
            .prop_flat_map(|pairs| (prop::sample::select(pairs.clone()), Just(pairs)))
            .prop_flat_map(|(repeated, mut pairs)| {
                pairs.push(repeated);
                (Just(repeated), Just(pairs).prop_shuffle())
            }),
    ) {
        prop_assert_eq!(
            AllowedPairs::try_from(listed),
            Err(ProfileError::DuplicatePair(repeated))
        );
    }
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

/// The error has no kind of its own (ADR-216 item 1): `serde_json`'s error, kept as its source,
/// says what is wrong.
#[rstest]
#[case::an_early_end("{", "EOF while parsing an object")]
#[case::not_json("{]", "key must be a string")]
#[case::not_the_profile_types("{}", "missing field `etsi`")]
fn an_unreadable_file_keeps_serdes_error_as_its_source(#[case] text: &str, #[case] cause: &str) {
    let error = ShippedProfiles::from_json(text).expect_err("unreadable");
    let source = std::error::Error::source(&error)
        .expect("serde_json's error")
        .to_string();
    assert!(source.contains(cause), "{source:?} does not say {cause:?}");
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
fn names_outside_the_lists_are_rejected() {
    assert!("ETSI".parse::<ProfileName>().is_err());
    assert!("custom".parse::<Regdb>().is_err());
    assert!("hash".parse::<ChannelSelection>().is_err());
    assert!("mesh6".parse::<Band>().is_err());
}
