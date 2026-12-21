// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Node settings in a scenario: `node.toml`'s own sections and keys (07 §9, ADR-091), so a scenario
//! sets a node the way an operator does and the node's parser checks every key.

use serde::de::{self, Deserialize, Deserializer};
use skein_common::config::{NodeId, NodeToml, NodeTomlError, Section};
use thiserror::Error;
use toml::{Table, Value};

/// Settings for some nodes of a scenario: a part of a `node.toml` without `node.id`, which the
/// scenario gives each node itself. Merged with the scenario's settings, a node's give its
/// `node.toml`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Settings(Table);

/// Settings that are not part of a valid `node.toml`, or that set the node ID.
#[derive(Debug, Error)]
pub enum SettingsError {
    /// `node.id` is set: the scenario numbers its nodes (`id`, or the lowest free IDs of a group).
    #[error("node.id comes from the scenario: the node's `id`, or its group")]
    NodeId,
    /// `gateway.uplink_enabled`, which the scenario reads, is not `true` or `false` (07 §9).
    /// `skein-common` keeps `[gateway]` a raw table until S6.02 types it.
    #[error("gateway.uplink_enabled is true or false")]
    UplinkEnabled,
    /// The node's parser refuses the settings.
    #[error("not node.toml settings")]
    NotNodeToml(#[source] NodeTomlError),
    /// The settings cannot be written as TOML text.
    #[error("the settings cannot be written as TOML")]
    Unwritable(#[source] toml::ser::Error),
}

impl SettingsError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::NodeId => "settings-node-id",
            Self::UplinkEnabled => "settings-uplink-enabled",
            Self::NotNodeToml(_) => "settings-not-node-toml",
            Self::Unwritable(_) => "settings-unwritable",
        }
    }
}

impl TryFrom<Table> for Settings {
    type Error = SettingsError;

    fn try_from(table: Table) -> Result<Self, Self::Error> {
        if node_section(&table).is_some_and(|node| node.contains_key("id")) {
            return Err(SettingsError::NodeId);
        }
        let uplink_enabled = table
            .get(GATEWAY)
            .and_then(Value::as_table)
            .and_then(|gateway| gateway.get(UPLINK_ENABLED));
        if uplink_enabled.is_some_and(|value| !value.is_bool()) {
            return Err(SettingsError::UplinkEnabled);
        }
        NodeToml::parse(write(&table)?).map_err(SettingsError::NotNodeToml)?;
        Ok(Self(table))
    }
}

impl<'de> Deserialize<'de> for Settings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let table = Table::deserialize(deserializer)?;
        // serde keeps a message alone, so the cause goes into it: the parser's message, without
        // a position in a text the scenario's author never sees.
        Self::try_from(table).map_err(|error| match &error {
            SettingsError::NotNodeToml(source) => {
                de::Error::custom(format_args!("{error}: {}", source.message()))
            }
            SettingsError::Unwritable(source) => {
                de::Error::custom(format_args!("{error}: {source}"))
            }
            SettingsError::NodeId | SettingsError::UplinkEnabled => de::Error::custom(&error),
        })
    }
}

/// The settings of a node, or of a group's members: the scenario's with the node's or group's
/// merged in, checked once when the scenario loads to make a valid `node.toml` with any node ID.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct NodeSettings {
    table: Table,
    checked: NodeToml,
}

impl NodeSettings {
    /// `scenario`'s settings with `own` merged in key by key (nested tables merge, other values
    /// and arrays are replaced).
    ///
    /// # Errors
    /// [`SettingsError`] if the merge is not a valid `node.toml`. Each part is one on its own and
    /// neither sets the node ID, so this would be a bug in the merge.
    pub(super) fn merge(scenario: &Settings, own: &Settings) -> Result<Self, SettingsError> {
        let table = merge(scenario.0.clone(), &own.0);
        let checked = NodeToml::parse(write(&table)?).map_err(SettingsError::NotNodeToml)?;
        Ok(Self { table, checked })
    }

    /// Whether `gateway.uplink_enabled` is `true`: its nodes are gateways (07 §9).
    pub(super) fn is_gateway(&self) -> bool {
        uplink_enabled(&self.checked)
    }

    /// The `node.toml` of node `id`: these settings, then the node ID.
    pub(super) fn node_toml(&self, id: NodeId) -> NodeToml {
        let mut table = self.table.clone();
        let node = table
            .entry("node")
            .or_insert_with(|| Value::Table(Table::new()));
        if let Value::Table(node) = node {
            node.insert("id".to_owned(), Value::Integer(i64::from(id.get())));
        }
        #[expect(
            clippy::expect_used,
            reason = "an invariant: the settings parsed as a node.toml without node.id (merge), \
                      where `node` is a table if present, and an ID of 1–254 is a value the \
                      parser takes"
        )]
        write(&table)
            .ok()
            .and_then(|text| NodeToml::parse(text).ok())
            .expect("checked settings with a node ID are a node.toml")
    }
}

/// `[gateway]` and its switch (07 §9). `skein-common` keeps `[gateway]` a raw table until the
/// gateway task types it (S6.02).
const GATEWAY: &str = "gateway";
const UPLINK_ENABLED: &str = "uplink_enabled";

/// Whether `node_toml` sets `gateway.uplink_enabled = true`.
pub(super) fn uplink_enabled(node_toml: &NodeToml) -> bool {
    node_toml
        .section(Section::Gateway)
        .and_then(|gateway| gateway.get(UPLINK_ENABLED))
        .and_then(Value::as_bool)
        == Some(true)
}

fn node_section(table: &Table) -> Option<&Table> {
    table.get("node").and_then(Value::as_table)
}

fn write(table: &Table) -> Result<String, SettingsError> {
    toml::to_string(table).map_err(SettingsError::Unwritable)
}

/// `base` with `over` merged in: keys of `over` win, nested tables merge, arrays are replaced as a
/// whole (as `node.toml` merges over `defaults.toml`, ADR-076).
fn merge(mut base: Table, over: &Table) -> Table {
    for (key, value) in over {
        let merged = match (base.remove(key), value) {
            (Some(Value::Table(base)), Value::Table(over)) => Value::Table(merge(base, over)),
            (_, value) => value.clone(),
        };
        base.insert(key.clone(), merged);
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(text: &str) -> Result<Settings, SettingsError> {
        Settings::try_from(text.parse::<Table>().expect("test TOML"))
    }

    fn id(n: u8) -> NodeId {
        NodeId::new(n).expect("test node ID")
    }

    #[test]
    fn settings_are_node_toml_without_the_node_id() {
        let cases = [
            ("nothing", "", Ok(())),
            (
                "node.toml keys",
                "node.mounting = \"ground\"\nradio.mesh24.antenna_gain_dbi = 5.0\n\
                 gateway.uplink_enabled = true\n",
                Ok(()),
            ),
            ("node ID", "node.id = 7\n", Err("settings-node-id")),
            (
                "unknown key",
                "node.mountng = \"ground\"\n",
                Err("settings-not-node-toml"),
            ),
            (
                "unknown section",
                "radios.mesh24.x = 1\n",
                Err("settings-not-node-toml"),
            ),
            (
                "wrong type",
                "node.mounting = 1\n",
                Err("settings-not-node-toml"),
            ),
            (
                "value out of range",
                "mesh.name = \"\"\n",
                Err("settings-not-node-toml"),
            ),
            (
                "image-only key",
                "radio.mesh5.enabled = false\n",
                Err("settings-not-node-toml"),
            ),
            (
                "the gateway switch as text",
                "gateway.uplink_enabled = \"true\"\n",
                Err("settings-uplink-enabled"),
            ),
            (
                "the gateway switch as a number",
                "gateway.uplink_enabled = 1\n",
                Err("settings-uplink-enabled"),
            ),
        ];
        for (what, text, expected) in cases {
            assert_eq!(
                settings(text).map(|_| ()).map_err(|e| e.kind()),
                expected,
                "{what}"
            );
        }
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
            .node_toml(id(7));
        assert_eq!(
            merged.mounting(),
            Some(skein_common::regulatory::Mounting::Uas)
        );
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
            .node_toml(id(254));
        let table: Table = merged.as_str().parse().expect("TOML");
        let expected: Table = "node.id = 254\n".parse().expect("TOML");
        assert_eq!(table, expected);
    }

    #[test]
    fn a_gateway_is_one_whose_uplink_is_enabled() {
        for (text, gateway) in [
            ("gateway.uplink_enabled = true\n", true),
            ("gateway.uplink_enabled = false\n", false),
            ("gateway.health_targets = []\n", false),
            ("", false),
        ] {
            let merged = NodeSettings::merge(&Settings::default(), &settings(text).expect("valid"))
                .expect("merged")
                .node_toml(id(1));
            assert_eq!(uplink_enabled(&merged), gateway, "{text:?}");
        }
    }

    #[test]
    fn a_settings_error_in_a_scenario_names_the_parsers_message_once() {
        let error =
            toml::from_str::<Settings>("node.mountng = \"ground\"\n").expect_err("unknown key");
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
}
