// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Node settings in a scenario: `node.toml`'s own sections and keys (07 §9, ADR-091), so a scenario
//! sets a node the way an operator does and the node's parser checks every key.

use serde::Deserialize;
use skein_common::config::{NodeId, NodeToml, NodeTomlError};
use skein_common::regulatory::Mounting;
use thiserror::Error;
use toml::{Table, Value};

/// Settings for some nodes of a scenario: a part of a `node.toml` without `node.id`, which the
/// scenario gives each node itself. Merging the scenario's settings with a node's and the node's ID
/// gives the node's `node.toml`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(try_from = "Table")]
pub struct Settings(Table);

/// Settings that are not part of a valid `node.toml`, or that set the node ID.
#[derive(Debug, Error)]
pub enum SettingsError {
    /// `node.id` is set: the scenario numbers its nodes (`id`, or the lowest free IDs of a group).
    #[error("node.id comes from the scenario: the node's `id`, or its group")]
    NodeId,
    /// The node's parser refuses the settings.
    #[error("not node.toml settings: {}", .0.message())]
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
        NodeToml::parse(write(&table)?).map_err(SettingsError::NotNodeToml)?;
        Ok(Self(table))
    }
}

impl Settings {
    /// The `node.toml` of node `id`: these settings, then `over` key by key (nested tables merge,
    /// other values and arrays are replaced), then the node ID.
    ///
    /// # Errors
    /// [`SettingsError`] if the merged file is not a valid `node.toml`. Each part is valid on its own
    /// and none sets the node ID, so this would be a bug in the merge.
    pub fn node_toml(&self, over: &Self, id: NodeId) -> Result<NodeToml, SettingsError> {
        let Self(mut table) = self.merged(over);
        let node = table
            .entry("node")
            .or_insert_with(|| Value::Table(Table::new()));
        if let Value::Table(node) = node {
            node.insert("id".to_owned(), Value::Integer(i64::from(id.get())));
        }
        NodeToml::parse(write(&table)?).map_err(SettingsError::NotNodeToml)
    }
}

/// `[gateway]`'s switch (07 §9). `skein-common` keeps `[gateway]` a raw table until the gateway
/// task types it (S6.02).
const GATEWAY: &str = "gateway";
const UPLINK_ENABLED: &str = "uplink_enabled";

impl Settings {
    /// These settings with `over` merged in, as [`Self::node_toml`] merges them.
    pub(super) fn merged(&self, over: &Self) -> Self {
        Self(merge(self.0.clone(), &over.0))
    }

    /// `node.mounting`, if set. The node's parser has checked the name.
    pub(super) fn mounting(&self) -> Option<Mounting> {
        node_section(&self.0)?
            .get("mounting")?
            .as_str()?
            .parse()
            .ok()
    }

    /// Whether `gateway.uplink_enabled` is `true`: the node is a gateway (07 §9).
    pub(super) fn is_gateway(&self) -> bool {
        self.0
            .get(GATEWAY)
            .and_then(Value::as_table)
            .and_then(|gateway| gateway.get(UPLINK_ENABLED))
            .and_then(Value::as_bool)
            == Some(true)
    }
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
        let merged: Table = scenario
            .node_toml(&node, id(7))
            .expect("merged")
            .as_str()
            .parse()
            .expect("TOML");
        let expected: Table = "node.profile = \"etsi\"\nnode.mounting = \"uas\"\nnode.id = 7\n\
             mesh.name = \"alpha\"\nradio.mesh24.antenna_gain_dbi = 3.0\n\
             radio.mesh24.feed_loss_db = 1.0\ngateway.health_targets = [\"c\"]\n"
            .parse()
            .expect("TOML");
        assert_eq!(merged, expected);
    }

    #[test]
    fn a_node_without_settings_gets_a_node_toml_with_its_id_alone() {
        let merged = Settings::default()
            .node_toml(&Settings::default(), id(254))
            .expect("merged");
        let table: Table = merged.as_str().parse().expect("TOML");
        let expected: Table = "node.id = 254\n".parse().expect("TOML");
        assert_eq!(table, expected);
    }
}
