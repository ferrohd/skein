// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Node identity and addressing (03 §8, 04 §9, ADR-079), and the mesh's identity (04 §4).
//!
//! Everything about a node's place in the mesh follows from its [`NodeId`] N: the deterministic
//! MACs ([`NodeId::mac`]), the management address `10.73.N.1` and the EUD DHCP pool.
//! The ID itself is set at provisioning (`node.toml` or the image); [`suggest`] only proposes one
//! derived from the hardware. The mesh is its [`MeshName`], also set at provisioning, and the
//! [`MeshId`] that follows from it.

use std::num::NonZeroU8;

mod address;
mod hardware;
mod mac;
mod mesh;

pub use address::{DhcpPool, Ipv4Interface, Ipv4Prefix, MESH_SUBNET, SERVICE_IP};
pub use hardware::{
    HardwareId, MACHINE_ID_PATH, MachineId, MachineIdError, SocUid, SocUidError, read_machine_id,
    suggest,
};
pub use mac::{MacAddress, MacParseError, MacRole, WIPHY_PERMANENT_ADDRESS, WIPHYS_DIR};
pub(crate) use mesh::check_text;
pub use mesh::{MeshId, MeshName, TextError};

/// Smallest node ID (04 §9).
pub const NODE_ID_MIN: u8 = 1;
/// Largest node ID (04 §9).
pub const NODE_ID_MAX: u8 = 254;
/// Number of node IDs, the modulus of the suggestion (ADR-079).
const NODE_ID_COUNT: NonZeroU8 = match NonZeroU8::new(NODE_ID_MAX - NODE_ID_MIN + 1) {
    Some(count) => count,
    None => panic!("there are node IDs"),
};

crate::ranged! {
    /// Node ID N, 1–254 (04 §9): `10.73.N.x` and the `NN` of the deterministic MACs.
    pub struct NodeId(u8): NODE_ID_MIN..=NODE_ID_MAX, display "{}";
    /// The number N.
    pub const fn get;
    /// A node ID outside 1–254.
    #[error("node ID must be {NODE_ID_MIN}–{NODE_ID_MAX}, got {0}")]
    pub struct NodeIdError(i64);
}

impl NodeId {
    /// Every node ID, ascending.
    pub fn all() -> impl Iterator<Item = Self> {
        (NODE_ID_MIN..=NODE_ID_MAX).map(Self)
    }
}

#[cfg(test)]
mod tests;
