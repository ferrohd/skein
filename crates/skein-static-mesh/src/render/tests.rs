// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the rendered files, from plans the node's checks build with `skein-common`'s fixtures
//! (the Nix output, `checks.rust-fixtures`).

use std::ffi::OsString;

use insta::{assert_snapshot, with_settings};
use rstest::rstest;
use skein_config::fixtures::DEFAULTS_TOML;
use skein_config::{self as config, BandVerdict, Inputs, NodeConfig};
use skein_profiles::fixtures::PROFILES_JSON;

use super::*;

/// Node 7 of the mesh `alpha`.
const GROUND: &str = "[node]\nid = 7\nmounting = \"ground\"\n[mesh]\nname = \"alpha\"\n";

fn node(node_toml: &str, profiles_json: &str) -> NodeConfig {
    config::assess(&Inputs {
        defaults_toml: DEFAULTS_TOML,
        node_toml: Some(node_toml),
        passphrase: Some(b"correct horse battery"),
        profiles_json,
    })
    .into_config()
    .expect("readable")
}

fn running(config: &NodeConfig, band: Band) -> RunningBand<'_> {
    let BandVerdict::Run(plan) = config.band(band) else {
        panic!("{band} runs")
    };
    RunningBand::new(plan)
}

fn mesh24(config: &NodeConfig) -> RunningBand<'_> {
    running(config, Band::Mesh24)
}

fn mesh5(config: &NodeConfig) -> RunningBand<'_> {
    running(config, Band::Mesh5)
}

fn wiphy(name: &str) -> WiphyName {
    WiphyName::try_from(OsString::from(name)).expect("one word")
}

/// Compares `text`, a file the node writes, with its snapshot `name`. insta compares a text
/// without its trailing whitespace and with CRLF as LF, and should that differ, also without the
/// line breaks and the `---` line it starts with (`SnapshotContents::eq`: `matches_latest`, then
/// `matches_legacy`), so what they leave out is checked here: every line ends in LF, the last one
/// too, nothing follows it, and no line break or `---` line comes before the first.
fn assert_file(name: &str, text: &str) {
    assert_eq!(
        text.trim_end().replace("\r\n", "\n") + "\n",
        text,
        "{name}: LF line ends, one at the end"
    );
    assert!(
        !text.starts_with(['\n', '\r']) && !text.starts_with("---\n"),
        "{name}: a line break or `---` line before the first line:\n{text}"
    );
    assert_snapshot!(name, text);
}

#[test]
fn mesh24_joins_skein_alpha_on_channel_1_with_the_settings_of_04_section_4_1() {
    let config = node(GROUND, PROFILES_JSON);
    let band = mesh24(&config);
    // The settings of 04 §4.1 with the etsi values, and SAE with the passphrase in hex.
    assert_file(
        "wpa_supplicant-mesh24.conf",
        &band.wpa_config().expect("fits").to_string(),
    );
    assert_eq!(
        (band.interface(), band.address().to_string()),
        ("mesh24", "02:73:00:07:00:24".to_owned())
    );
}

#[test]
fn mesh5_joins_on_the_primary_of_the_meshs_first_pair() {
    let config = node(GROUND, PROFILES_JSON);
    let band = mesh5(&config);
    // "skein-alpha" starts on 100+104 (the golden vector of tools/chan-seq-reference): 5500 MHz.
    assert_file(
        "wpa_supplicant-mesh5.conf",
        &band.wpa_config().expect("fits").to_string(),
    );
    assert_eq!(
        (band.interface(), band.address().to_string()),
        ("mesh5", "02:73:00:07:00:05".to_owned())
    );
}

#[test]
fn mesh5_follows_the_meshs_own_order_not_the_lowest_pair() {
    // "skein-a" starts on 132+136 (tools/chan-seq-reference): 5660 MHz.
    let config = node(
        "[node]\nid = 7\nmounting = \"ground\"\n[mesh]\nname = \"a\"\n",
        PROFILES_JSON,
    );
    let text = mesh5(&config).wpa_config().expect("fits").to_string();
    assert!(text.contains("\n    frequency=5660\n"), "{text}");
    assert!(text.contains("\n    ssid=736b65696e2d61\n"), "{text}");
}

#[test]
fn a_configuration_is_rendered_into_a_buffer_of_its_own_size() {
    let config = node(GROUND, PROFILES_JSON);
    for band in [mesh24(&config), mesh5(&config)] {
        let what = band.band();
        let text = band.wpa_config().expect("fits").render().expect("rendered");
        assert_eq!(
            *text,
            band.wpa_config().expect("fits").to_string(),
            "{what}"
        );
        assert_eq!(
            text.capacity(),
            text.len(),
            "{what}: grown, leaving a copy behind"
        );
    }
}

#[test]
fn an_open_profile_joins_without_sae() {
    let open = PROFILES_JSON.replacen("\"crypto\": true", "\"crypto\": false", 1);
    assert_ne!(open, PROFILES_JSON, "the fixture sets crypto");
    let config = node(GROUND, &open);
    let text = mesh24(&config).wpa_config().expect("fits").to_string();
    with_settings!({ snapshot_suffix => "open" }, {
        assert_file("wpa_supplicant-mesh24.conf", &text);
    });
}

#[rstest]
#[case::the_shipped_value("255", Some("255"))]
#[case::the_largest_c_int("2147483647", Some("2147483647"))]
#[case::one_more_than_a_c_int_holds("2147483648", None)]
fn the_plink_timeouts_are_written_in_milliseconds_up_to_what_a_c_int_holds(
    #[case] millis: &str,
    #[case] written: Option<&str>,
) {
    const SHIPPED: &str = "\"plinkTimeouts\": 255";
    assert!(
        PROFILES_JSON.contains(SHIPPED),
        "the fixture sets plinkTimeouts"
    );
    let profiles = PROFILES_JSON.replacen(SHIPPED, &format!("\"plinkTimeouts\": {millis}"), 1);
    let config = node(GROUND, &profiles);
    match (mesh24(&config).wpa_config(), written) {
        (Ok(wpa), Some(written)) => {
            let text = wpa.to_string();
            for timer in ["Retry", "Confirm", "Holding"] {
                let line = format!("\n    dot11Mesh{timer}Timeout={written}\n");
                assert!(text.contains(&line), "{text}");
            }
        }
        (Err(error), None) => assert_eq!(
            error.to_string(),
            format!("peer-link timeouts of {millis} ms are more than wpa_supplicant reads")
        ),
        (result, expected) => panic!("{result:?}, expected {expected:?}"),
    }
}

#[test]
fn the_setup_values_are_the_bands_radios_and_the_04_section_9_addresses() {
    let config = node(GROUND, PROFILES_JSON);
    let bands = [
        (mesh24(&config), wiphy("skein-7-mesh24")),
        (mesh5(&config), wiphy("skein-7-mesh5")),
    ];
    assert_file("static-mesh.env", &SetupEnv { bands: &bands }.to_string());
    assert_eq!(SetupEnv { bands: &[] }.to_string(), "BANDS=\"\"\n");
}
