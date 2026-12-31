// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! radiod's bodies from the validator's types (skein-common's `config`): what radiod's shell
//! converts, so skein-api's library names nothing of the validator (S3.16j). Free functions, as
//! the shell will hold them when it takes this file (S3.01m), since an `impl From` between two
//! foreign types is refused there as here (E0117). Each maps a value onto its wire form and
//! decides nothing; [`tests`] pins each label mirror to the validator's, for every variant. With
//! them goes [`reference_node`], the bodies of the validator's reference node, so the file is whole.

use skein_api::radiod::{
    Assessment, BandState, ConfigErrorKind, ConfigProblem, Configuration, DownReason, MissingItem,
    MissingItems,
};
use skein_common::config::{self, BandVerdict, ConfigError, Inputs, NodeConfig, PlanMesh};
use skein_common::error::ErrorChain;
use skein_common::fixtures::{DEFAULTS_TOML, PROFILES_JSON};
use skein_common::non_empty::NonEmpty;
use skein_common::regulatory::PerBand;

/// What the configuration lets radiod do: the configuration it read, or the error that keeps both
/// bands down.
pub(crate) fn assessment<M: PlanMesh>(assessment: &config::Assessment<M>) -> Assessment {
    match assessment.config() {
        Ok(config) => Assessment::Read(configuration(config)),
        Err(error) => Assessment::Unreadable {
            error: config_problem(error),
        },
    }
}

/// A configuration radiod read: its profile, its mounting and each band's state.
pub(crate) fn configuration<M: PlanMesh>(config: &NodeConfig<M>) -> Configuration {
    Configuration {
        profile: config.profile(),
        mounting: config.mounting(),
        bands: PerBand::new(band_state(config.mesh24()), band_state(config.mesh5())),
    }
}

/// What a band does: run, without its plan, or down for its reason.
pub(crate) fn band_state<P>(verdict: &BandVerdict<P>) -> BandState {
    match verdict {
        BandVerdict::Run(_) => BandState::Run,
        BandVerdict::Down(reason) => BandState::Down(down_reason(reason)),
    }
}

/// Why a band stays down, with the missing items of a node that is not provisioned and none of the
/// other reasons' data.
pub(crate) fn down_reason(reason: &config::DownReason) -> DownReason {
    match reason {
        config::DownReason::Unreadable => DownReason::Unreadable,
        config::DownReason::DisabledInImage => DownReason::DisabledInImage,
        config::DownReason::NotProvisioned(items) => {
            DownReason::NotProvisioned(missing_items(items))
        }
        config::DownReason::CallsignRequired => DownReason::CallsignRequired,
        config::DownReason::MountingUnset => DownReason::MountingUnset,
        config::DownReason::MountingForbids(_) => DownReason::MountingForbids,
        config::DownReason::Antenna(_) => DownReason::Antenna,
        config::DownReason::TxPowerBelowMinimum(_) => DownReason::TxPowerBelowMinimum,
    }
}

/// What a node that is not provisioned lacks, each item once and in order.
pub(crate) fn missing_items(items: &NonEmpty<config::MissingItem>) -> MissingItems {
    MissingItems::from(items.mapped_ref(missing_item))
}

/// One missing item, without what is wrong with the passphrase.
pub(crate) const fn missing_item(item: &config::MissingItem) -> MissingItem {
    match item {
        config::MissingItem::NodeId => MissingItem::NodeId,
        config::MissingItem::MeshName => MissingItem::MeshName,
        config::MissingItem::Passphrase(_) => MissingItem::Passphrase,
    }
}

/// Why the configuration cannot be read: the error's kind, and its message with its sources.
pub(crate) fn config_problem(error: &ConfigError) -> ConfigProblem {
    ConfigProblem {
        kind: config_error_kind(error),
        message: ErrorChain(error).to_string(),
    }
}

/// The kind of a configuration error.
pub(crate) const fn config_error_kind(error: &ConfigError) -> ConfigErrorKind {
    match error {
        ConfigError::Defaults(_) => ConfigErrorKind::Defaults,
        ConfigError::Node(_) => ConfigErrorKind::Node,
        ConfigError::Profiles(_) => ConfigErrorKind::Profiles,
        ConfigError::Missing(_) => ConfigErrorKind::Missing,
        ConfigError::ProfileNotShipped(_) => ConfigErrorKind::ProfileNotShipped,
        ConfigError::Io { .. } => ConfigErrorKind::Io,
    }
}

/// The test nodes' `mesh-passphrase` file: test data, not a secret.
pub(crate) const PASSPHRASE: &[u8] = b"correct horse battery\n";

/// What radiod reports of skein-common's reference node (its `defaults.toml` and `profiles.json`,
/// `skein_common::fixtures`) with this `node.toml` and `mesh-passphrase` file, `None` for a file
/// that does not exist: the validator's assessment, as a body.
pub(crate) fn reference_node(node_toml: Option<&str>, passphrase: Option<&[u8]>) -> Assessment {
    assessment(&config::assess(&Inputs {
        defaults_toml: DEFAULTS_TOML,
        node_toml,
        passphrase,
        profiles_json: PROFILES_JSON,
    }))
}

#[cfg(test)]
mod tests;
