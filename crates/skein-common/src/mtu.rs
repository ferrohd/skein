// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The MTUs of a node's mesh points and of the mesh's IP link (04 §4.3, ADR-053): the mesh points'
//! leave room for batman-adv's overhead, so `bat0` carries 1500-byte frames without fragmenting
//! them.

/// The MTU of `mesh24` and `mesh5` (04 §4.1, §4.3): a 1500-byte frame of `bat0` with its inner
/// Ethernet header, batman-adv's unicast header and room for a VLAN tag.
pub const MESH_MTU: u16 = 1560;

/// The MTU of `bat0` and of `br0`, which bridges it to the EUD port (04 §4.3, §7): the largest
/// IPv4 packet the mesh carries whole.
pub const BAT0_MTU: u16 = 1500;
