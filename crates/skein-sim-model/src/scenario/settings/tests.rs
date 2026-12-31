// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of the node settings in a scenario, each key checked by the node's parser.

use rstest::rstest;
use skein_common::testing::node_id;

use super::*;

fn settings(text: &str) -> Result<Settings, SettingsError> {
    Settings::try_from(text.parse::<Table>().expect("test TOML"))
}

#[rstest]
#[case::nothing("", Ok(()))]
#[case::node_toml_keys(
    "node.mounting = \"ground\"\nradio.mesh24.antenna_gain_dbi = 5.0\n\
     gateway.uplink_enabled = true\n",
    Ok(())
)]
#[case::node_id("node.id = 7\n", Err("settings-node-id"))]
#[case::node_as_an_array_its_id_included(
    "node = [7, \"IU0XYZ\", \"etsi\", \"ground\"]\n",
    Err("settings-not-node-toml")
)]
#[case::unknown_key("node.mountng = \"ground\"\n", Err("settings-not-node-toml"))]
#[case::unknown_section("radios.mesh24.x = 1\n", Err("settings-not-node-toml"))]
#[case::wrong_type("node.mounting = 1\n", Err("settings-not-node-toml"))]
#[case::value_out_of_range("mesh.name = \"\"\n", Err("settings-not-node-toml"))]
#[case::image_only_key("radio.mesh5.enabled = false\n", Err("settings-not-node-toml"))]
#[case::the_gateway_switch_as_text(
    "gateway.uplink_enabled = \"true\"\n",
    Err("settings-uplink-enabled")
)]
#[case::the_gateway_switch_as_a_number(
    "gateway.uplink_enabled = 1\n",
    Err("settings-uplink-enabled")
)]
#[case::the_gateway_as_a_datetime("gateway = 1979-05-27\n", Err("settings-not-node-toml"))]
fn settings_are_node_toml_without_the_node_id(
    #[case] text: &str,
    #[case] expected: Result<(), &str>,
) {
    assert_eq!(settings(text).map(|_| ()).map_err(|e| e.kind()), expected);
}

#[test]
fn a_nodes_settings_override_the_scenarios_key_by_key_and_get_its_id() {
    let scenario = settings(
        "node.profile = \"etsi\"\nnode.mounting = \"ground\"\nmesh.name = \"alpha\"\n\
         radio.mesh24.antenna_gain_dbi = 5.0\nradio.mesh24.feed_loss_db = 1.0\n\
         gateway.health_targets = [\"a\", \"b\"]\n",
    )
    .expect("scenario settings");
    let node = settings(
        "node.mounting = \"uas\"\nradio.mesh24.antenna_gain_dbi = 3.0\n\
         gateway.health_targets = [\"c\"]\n",
    )
    .expect("node settings");
    let merged = NodeSettings::merge(&scenario, &node)
        .expect("merged")
        .node_toml(node_id(7));
    assert_eq!(merged.mounting(), Some(skein_common::radio::Mounting::Uas));
    let toml: Table = merged.as_str().parse().expect("TOML");
    let expected: Table = "node.profile = \"etsi\"\nnode.mounting = \"uas\"\nnode.id = 7\n\
         mesh.name = \"alpha\"\nradio.mesh24.antenna_gain_dbi = 3.0\n\
         radio.mesh24.feed_loss_db = 1.0\ngateway.health_targets = [\"c\"]\n"
        .parse()
        .expect("TOML");
    assert_eq!(toml, expected);
}

#[test]
fn a_node_without_settings_gets_a_node_toml_with_its_id_alone() {
    let merged = NodeSettings::merge(&Settings::default(), &Settings::default())
        .expect("merged")
        .node_toml(node_id(254));
    let table: Table = merged.as_str().parse().expect("TOML");
    let expected: Table = "node.id = 254\n".parse().expect("TOML");
    assert_eq!(table, expected);
}

#[rstest]
#[case::the_uplink_enabled("gateway.uplink_enabled = true\n", true)]
#[case::the_uplink_disabled("gateway.uplink_enabled = false\n", false)]
#[case::gateway_settings_without_the_switch("gateway.health_targets = []\n", false)]
#[case::no_settings("", false)]
fn a_gateway_is_one_whose_uplink_is_enabled(#[case] text: &str, #[case] gateway: bool) {
    let merged = NodeSettings::merge(&Settings::default(), &settings(text).expect("valid"))
        .expect("merged")
        .node_toml(node_id(1));
    assert_eq!(uplink_enabled(&merged), gateway);
}

#[test]
fn a_settings_error_in_a_scenario_names_the_parsers_message_once() {
    let error = toml::from_str::<Settings>("node.mountng = \"ground\"\n").expect_err("unknown key");
    let message = error.message();
    assert!(
        message.starts_with("not node.toml settings: unknown field `mountng`"),
        "{message}"
    );
    assert_eq!(
        message.matches("not node.toml settings").count(),
        1,
        "{message}"
    );
}
