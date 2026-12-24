// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `profiles.json` as serde reads it: one type for each object Nix writes that needs a conversion,
//! and the field helpers. Each domain type converts its raw type next to its own definition.

use std::num::NonZeroU64;

use serde::{Deserialize, Deserializer};

use super::band::{AllowedPairs, ChannelSelection, Mesh5Band, Mesh24Band, ProfileError};
use super::link::{LinkSettings, RssiThreshold};
use super::{Mountings, Regdb, Regdomain};
use crate::non_empty::NonEmpty;
use crate::regulatory::{Channel24, PerBand};
use crate::units::{Dbm, TimeUnits};

/// A list with at least one element (Nix `nonEmptyListOf`, ADR-095).
fn non_empty<'de, D, T>(deserializer: D) -> Result<NonEmpty<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    NonEmpty::try_from_vec(Vec::<T>::deserialize(deserializer)?)
        .ok()
        .ok_or_else(|| serde::de::Error::invalid_length(0, &"at least one element"))
}

/// A required field whose value may be `null` (Nix `nullOr` without a default): unlike a plain
/// `Option`, a missing key is an error.
fn nullable<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer)
}

/// Accepts only a width of 40 MHz (the profile types allow nothing else).
fn width_40<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    match u64::deserialize(deserializer)? {
        40 => Ok(()),
        other => Err(serde::de::Error::custom(ProfileError::Width(other))),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct RawMesh24 {
    pub(super) channel: Channel24,
    #[serde(rename = "widthMHz", deserialize_with = "width_40")]
    pub(super) width: (),
    #[serde(deserialize_with = "nullable")]
    pub(super) max_eirp_dbm: Option<Dbm>,
    #[serde(default)]
    pub(super) max_conducted_dbm: Option<Dbm>,
    pub(super) dfs: bool,
    pub(super) cac_s: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct RawMesh5 {
    pub(super) allowed_pairs: AllowedPairs,
    pub(super) channel_selection: ChannelSelection,
    #[serde(rename = "widthMHz", deserialize_with = "width_40")]
    pub(super) width: (),
    #[serde(deserialize_with = "nullable")]
    pub(super) max_eirp_dbm: Option<Dbm>,
    #[serde(default)]
    pub(super) max_conducted_dbm: Option<Dbm>,
    pub(super) dfs: bool,
    pub(super) cac_s: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawBands {
    pub(super) mesh24: Mesh24Band,
    pub(super) mesh5: Mesh5Band,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct RawMeshLink {
    #[serde(rename = "beaconIntTU")]
    pub(super) beacon_int_tu: TimeUnits,
    #[serde(deserialize_with = "non_empty")]
    pub(super) basic_rates_mbps: NonEmpty<NonZeroU64>,
    pub(super) mcast_rate_mbps: NonZeroU64,
    pub(super) rssi_threshold_dbm: PerBand<RssiThreshold>,
    pub(super) distance_m: PerBand<NonZeroU64>,
    pub(super) max_peer_links: NonZeroU64,
    pub(super) plink_timeouts: NonZeroU64,
    pub(super) max_inactivity_s: NonZeroU64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct RawBatman {
    pub(super) orig_interval_ms: NonZeroU64,
    pub(super) elp_interval_ms: PerBand<NonZeroU64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the profile JSON written by Nix (05 §2.1); Profile turns each flag into an enum"
)]
pub(super) struct RawProfile {
    pub(super) regdomain: Regdomain,
    pub(super) regdb: Regdb,
    pub(super) crypto: bool,
    pub(super) callsign_id: bool,
    pub(super) ham_traffic_warning: bool,
    pub(super) gateway_allowed: bool,
    pub(super) mountings: Mountings,
    pub(super) bands: RawBands,
    pub(super) mesh: LinkSettings,
    pub(super) batman: RawBatman,
    pub(super) gossip_interval_s: NonZeroU64,
}
