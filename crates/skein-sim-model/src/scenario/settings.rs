// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Node settings in a scenario: `node.toml`'s own sections and keys (07 §9, ADR-091), so a scenario
//! sets a node the way an operator does and the node's parser checks every key.

use serde::de::{self, Deserialize, Deserializer};
use skein_common::identity::NodeId;
use skein_common::radio::Mounting;
use skein_settings::{NodeToml, NodeTomlError, Section, merge_tables};
use thiserror::Error;
use toml::{Table, Value};

/// Settings for some nodes of a scenario: a part of a `node.toml` without `node.id`, which the
/// scenario gives each node itself. Merged with the scenario's settings, a node's give its
/// `node.toml`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Settings(Table);

/// Settings that are not part of a valid `node.toml`, or that set the node ID.
#[derive(Debug, Error)]
pub(crate) enum SettingsError {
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
    /// `scenario`'s settings with `own` merged in key by key, as `node.toml` overrides
    /// `defaults.toml` ([`merge_tables`]: nested tables merge, other values and arrays are
    /// replaced).
    ///
    /// # Errors
    /// [`SettingsError`] if the merge is not a valid `node.toml`. Each part is one on its own and
    /// neither sets the node ID, so this would be a bug in the merge.
    pub(super) fn merge(scenario: &Settings, own: &Settings) -> Result<Self, SettingsError> {
        let table = merge_tables(scenario.0.clone(), own.0.clone());
        let checked = NodeToml::parse(write(&table)?).map_err(SettingsError::NotNodeToml)?;
        Ok(Self { table, checked })
    }

    /// Whether `gateway.uplink_enabled` is `true`: its nodes are gateways (07 §9).
    pub(super) fn is_gateway(&self) -> bool {
        uplink_enabled(&self.checked)
    }

    /// `node.mounting`, if set: `mesh5` needs `ground`.
    pub(super) const fn mounting(&self) -> Option<Mounting> {
        self.checked.mounting()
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

/// `[gateway]`'s switch, the one key of it the scenario reads (07 §9); the rest is the gateway
/// task's (S6.02).
#[derive(serde::Deserialize)]
struct GatewaySwitch {
    #[serde(default)]
    uplink_enabled: bool,
}

/// Whether `node_toml` sets `gateway.uplink_enabled = true`: a scenario's settings are checked to
/// set it `true` or `false` when they load ([`Settings`]'s `TryFrom`), so any other value is none.
pub(super) fn uplink_enabled(node_toml: &NodeToml) -> bool {
    node_toml
        .section::<GatewaySwitch>(Section::Gateway)
        .ok()
        .flatten()
        .is_some_and(|gateway| gateway.uplink_enabled)
}

fn node_section(table: &Table) -> Option<&Table> {
    table.get("node").and_then(Value::as_table)
}

fn write(table: &Table) -> Result<String, SettingsError> {
    toml::to_string(table).map_err(SettingsError::Unwritable)
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
