// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the rendered files, from plans the node's checks build with `skein-common`'s fixtures
//! (the Nix output, `checks.rust-fixtures`).

use std::ffi::OsString;

use skein_common::config::{self, BandVerdict, Inputs, NodeConfig};
use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};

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

/// The settings of 04 §4.1 with the etsi values, then a band's own lines.
fn expected(frequency: &str, noscan: &str, rssi: &str, security: &str) -> String {
    format!(
        "ctrl_interface=/run/wpa_supplicant\n\
         country=IT\n\
         user_mpm=1\n\
         max_peer_links=16\n\
         mesh_max_inactivity=30\n\
         network={{\n\
         \x20   ssid=736b65696e2d616c706861\n\
         \x20   mode=5\n\
         \x20   frequency={frequency}\n\
         \x20   fixed_freq=1\n\
         \x20   ht40=1\n\
         \x20   he=1\n\
         \x20   max_oper_chwidth=0\n\
         {noscan}\
         \x20   beacon_int=200\n\
         \x20   mesh_basic_rates=60 120 240\n\
         \x20   mcast_rate=24\n\
         \x20   mesh_fwding=0\n\
         \x20   mesh_rssi_threshold={rssi}\n\
         \x20   dot11MeshRetryTimeout=255\n\
         \x20   dot11MeshConfirmTimeout=255\n\
         \x20   dot11MeshHoldingTimeout=255\n\
         {security}\
         }}\n"
    )
}

/// SAE with the passphrase "correct horse battery" in hex.
const SAE: &str = "    key_mgmt=SAE\n\
                   \x20   sae_password=636f727265637420686f7273652062617474657279\n\
                   \x20   pairwise=CCMP\n\
                   \x20   group=CCMP\n\
                   \x20   ieee80211w=2\n";

#[test]
fn mesh24_joins_skein_alpha_on_channel_1_with_the_settings_of_04_section_4_1() {
    let config = node(GROUND, PROFILES_JSON);
    let band = mesh24(&config);
    assert_eq!(
        band.wpa_config().expect("fits").to_string(),
        expected("2412", "    noscan=1\n", "-80", SAE)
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
    assert_eq!(
        band.wpa_config().expect("fits").to_string(),
        expected("5500", "", "-82", SAE)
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
    assert_eq!(
        mesh24(&config).wpa_config().expect("fits").to_string(),
        expected("2412", "    noscan=1\n", "-80", "    key_mgmt=NONE\n")
    );
}

#[test]
fn the_plink_timeouts_are_written_in_milliseconds_up_to_what_a_c_int_holds() {
    const SHIPPED: &str = "\"plinkTimeouts\": 255";
    assert!(
        PROFILES_JSON.contains(SHIPPED),
        "the fixture sets plinkTimeouts"
    );
    for (millis, written) in [
        ("255", Some("255")),
        ("2147483647", Some("2147483647")),
        ("2147483648", None),
    ] {
        let profiles = PROFILES_JSON.replacen(SHIPPED, &format!("\"plinkTimeouts\": {millis}"), 1);
        let config = node(GROUND, &profiles);
        match (mesh24(&config).wpa_config(), written) {
            (Ok(wpa), Some(written)) => {
                let text = wpa.to_string();
                for timer in ["Retry", "Confirm", "Holding"] {
                    let line = format!("\n    dot11Mesh{timer}Timeout={written}\n");
                    assert!(text.contains(&line), "{millis} ms: {text}");
                }
            }
            (Err(error), None) => assert_eq!(
                error.to_string(),
                format!("peer-link timeouts of {millis} ms are more than wpa_supplicant reads")
            ),
            (result, expected) => panic!("{millis} ms: {result:?}, expected {expected:?}"),
        }
    }
}

#[test]
fn the_setup_values_are_the_bands_radios_and_the_04_section_9_addresses() {
    let config = node(GROUND, PROFILES_JSON);
    let bands = [
        (mesh24(&config), wiphy("skein-7-mesh24")),
        (mesh5(&config), wiphy("skein-7-mesh5")),
    ];
    assert_eq!(
        SetupEnv { bands: &bands }.to_string(),
        "BANDS=\"mesh24 mesh5\"\n\
         PHY_mesh24=skein-7-mesh24\n\
         MAC_mesh24=02:73:00:07:00:24\n\
         PHY_mesh5=skein-7-mesh5\n\
         MAC_mesh5=02:73:00:07:00:05\n\
         MESH_MTU=1560\n\
         BRIDGE_MAC=02:73:00:07:00:01\n\
         BRIDGE_ADDRESS=10.73.7.1/16\n"
    );
    assert_eq!(SetupEnv { bands: &[] }.to_string(), "BANDS=\"\"\n");
}
