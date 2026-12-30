// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Optional fields whose key is required: `null` says that a field has no value, and a body
//! without the key is refused, so each body has one form (ADR-177 item 4). serde's derive reads a
//! missing `Option` field as `None`; a field that names this with
//! `#[serde(deserialize_with = "crate::nullable::deserialize")]` does not.

use serde::{Deserialize, Deserializer};

/// Reads the value, or `null`.
pub(crate) fn deserialize<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::deserialize(deserializer)
}
