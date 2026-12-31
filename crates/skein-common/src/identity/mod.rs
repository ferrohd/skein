// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Node identity and addressing (03 §8, 04 §9, ADR-079), the mesh's identity (04 §4), and the
//! node's callsign (ADR-076 item 6).
//!
//! Everything about a node's place in the mesh follows from its [`NodeId`] N: the deterministic
//! MACs ([`NodeId::mac`]), the management address `10.73.N.1` and the EUD DHCP pool.
//! The ID itself is set at provisioning (`node.toml` or the image); the dashboard's suggestion,
//! `node-id-v1`, only proposes one derived from the hardware. The mesh is its [`MeshName`], also
//! set at provisioning, and the [`MeshId`] that follows from it. A [`Callsign`] follows the mesh
//! name's free-text rule.

use std::fmt;
use std::num::NonZeroU8;
use std::ops::RangeInclusive;

use serde::Deserialize;
use thiserror::Error;

mod address;
mod callsign;
mod mac;
mod mesh;

pub use address::{DhcpPool, Ipv4Interface, Ipv4Prefix, MESH_BROADCAST, MESH_SUBNET, SERVICE_IP};
pub use callsign::Callsign;
pub use mac::{MacAddress, MacParseError, MacRole, WIPHY_PERMANENT_ADDRESS, WIPHYS_DIR};
pub use mesh::{MeshId, MeshName, TextError};

/// Node ID N, 1–254 (04 §9): `10.73.N.x` and the `NN` of the deterministic MACs.
///
/// The field is private, so code outside this module cannot build one unchecked:
///
/// ```compile_fail,E0423
/// use std::num::NonZeroU8;
///
/// use skein_common::identity::NodeId;
///
/// let broadcast = NodeId(NonZeroU8::MAX);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct NodeId(NonZeroU8);

impl NodeId {
    /// The node IDs, 1–254 (04 §9).
    pub const RANGE: RangeInclusive<u8> = 1..=254;

    /// The value `n`, if it is in range.
    #[must_use]
    pub const fn new(n: u8) -> Option<Self> {
        match NonZeroU8::new(n) {
            Some(id) if n >= *Self::RANGE.start() && n <= *Self::RANGE.end() => Some(Self(id)),
            _ => None,
        }
    }

    /// The number N.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0.get()
    }

    /// Every node ID, ascending.
    pub fn all() -> impl Iterator<Item = Self> {
        Self::RANGE.filter_map(Self::new)
    }
}

impl TryFrom<i64> for NodeId {
    type Error = NodeIdError;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        u8::try_from(value)
            .ok()
            .filter(|n| Self::RANGE.contains(n))
            .and_then(NonZeroU8::new)
            .map(Self)
            .ok_or(NodeIdError(value))
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// A node ID outside 1–254.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error(
    "node ID must be {min}–{max}, got {0}",
    min = NodeId::RANGE.start(),
    max = NodeId::RANGE.end()
)]
pub struct NodeIdError(i64);

#[cfg(test)]
mod tests;
