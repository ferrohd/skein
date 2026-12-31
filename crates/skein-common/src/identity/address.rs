// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The address plan (04 §9): mesh subnet and its broadcast address, per-node addresses and the
//! anycast service IP.

use std::fmt;
use std::net::Ipv4Addr;

use super::NodeId;

/// First two octets of every mesh address: `10.73.0.0/16` (04 §9).
const MESH_OCTET_0: u8 = 10;
const MESH_OCTET_1: u8 = 73;
/// Host part of a node's management address `10.73.N.1` (04 §9).
const MANAGEMENT_HOST: u8 = 1;
/// First and last host of a node's EUD DHCP pool `10.73.N.100–199` (04 §9).
const EUD_POOL_FIRST_HOST: u8 = 100;
const EUD_POOL_LAST_HOST: u8 = 199;

/// The mesh subnet `10.73.0.0/16` (04 §9).
pub const MESH_SUBNET: Ipv4Prefix =
    Ipv4Prefix::new(Ipv4Addr::new(MESH_OCTET_0, MESH_OCTET_1, 0, 0), 16);

/// The mesh subnet's broadcast address `10.73.255.255` (04 §9): every host bit of [`MESH_SUBNET`]
/// set. A datagram to it reaches every EUD and node of the mesh, as batman-adv floods it
/// (ADR-140).
pub const MESH_BROADCAST: Ipv4Addr = match MESH_SUBNET.broadcast() {
    Some(address) => address,
    None => panic!("the mesh subnet has a broadcast address"),
};

/// The longest prefix with a broadcast address: a /31 has none, its two addresses are both hosts
/// (RFC 3021 §2.2), and a /32 is one host.
const LONGEST_WITH_BROADCAST: u8 = 30;

/// The anycast EUD service IP `10.73.255.254` on `br0` of every node, never on `bat0` (04 §9,
/// ADR-065). Outside every node's `10.73.N.0/24`, because N ≤ 254.
pub const SERVICE_IP: Ipv4Addr = Ipv4Addr::new(MESH_OCTET_0, MESH_OCTET_1, 255, 254);

/// An IPv4 prefix: a network address with its host bits zero and a length of 0–32.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ipv4Prefix {
    network: Ipv4Addr,
    length: u8,
}

impl Ipv4Prefix {
    /// The prefix `network/length`.
    ///
    /// # Panics
    /// If `length` exceeds 32 or `network` has host bits set; only used for constants.
    #[must_use]
    pub(crate) const fn new(network: Ipv4Addr, length: u8) -> Self {
        assert!(length <= 32, "IPv4 prefix length above 32");
        assert!(
            network.to_bits() & !Self::mask(length) == 0,
            "host bits set in an IPv4 prefix"
        );
        Self { network, length }
    }

    #[expect(
        clippy::as_conversions,
        reason = "u8 to u32 widens; From is not callable in a const fn"
    )]
    const fn mask(length: u8) -> u32 {
        // A shift of 32 (length 0) is None: no network bits.
        match u32::MAX.checked_shl(u32::BITS.saturating_sub(length as u32)) {
            Some(mask) => mask,
            None => 0,
        }
    }

    /// The network address.
    #[must_use]
    pub const fn network(self) -> Ipv4Addr {
        self.network
    }

    /// The prefix length in bits.
    #[must_use]
    pub const fn prefix_length(self) -> u8 {
        self.length
    }

    /// Whether `address` lies in the prefix.
    #[must_use]
    pub const fn contains(self, address: Ipv4Addr) -> bool {
        address.to_bits() & Self::mask(self.length) == self.network.to_bits()
    }

    /// The broadcast address, every host bit set (RFC 919, RFC 922); none for a /31 or a /32.
    #[must_use]
    pub(crate) const fn broadcast(self) -> Option<Ipv4Addr> {
        if self.length > LONGEST_WITH_BROADCAST {
            return None;
        }
        Some(Ipv4Addr::from_bits(
            self.network.to_bits() | !Self::mask(self.length),
        ))
    }
}

impl fmt::Display for Ipv4Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.network, self.length)
    }
}

/// An address on an interface with the length of its network's prefix, as `ip address add` takes
/// it: `10.73.7.1/16`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ipv4Interface {
    address: Ipv4Addr,
    network: Ipv4Prefix,
}

impl Ipv4Interface {
    /// The address.
    #[must_use]
    pub const fn address(self) -> Ipv4Addr {
        self.address
    }

    /// The network's prefix length in bits.
    #[must_use]
    pub(crate) const fn prefix_length(self) -> u8 {
        self.network.prefix_length()
    }
}

impl fmt::Display for Ipv4Interface {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.address, self.prefix_length())
    }
}

/// A node's EUD DHCP pool `10.73.N.100–199` (04 §9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DhcpPool {
    node: NodeId,
}

impl DhcpPool {
    /// First address of the pool.
    #[must_use]
    pub const fn first(self) -> Ipv4Addr {
        self.node.host(EUD_POOL_FIRST_HOST)
    }

    /// Last address of the pool (inclusive).
    #[must_use]
    pub const fn last(self) -> Ipv4Addr {
        self.node.host(EUD_POOL_LAST_HOST)
    }

    /// Whether `address` is in the pool.
    #[must_use]
    pub fn contains(self, address: Ipv4Addr) -> bool {
        (self.first()..=self.last()).contains(&address)
    }
}

impl NodeId {
    /// `10.73.N.host`.
    const fn host(self, host: u8) -> Ipv4Addr {
        Ipv4Addr::new(MESH_OCTET_0, MESH_OCTET_1, self.get(), host)
    }

    /// The management address `10.73.N.1` on `br0` (04 §9).
    #[must_use]
    pub const fn management_ip(self) -> Ipv4Addr {
        self.host(MANAGEMENT_HOST)
    }

    /// `br0`'s address: the management address in the mesh subnet, `10.73.N.1/16` (04 §7, §9).
    #[must_use]
    pub const fn bridge_address(self) -> Ipv4Interface {
        Ipv4Interface {
            address: self.management_ip(),
            network: MESH_SUBNET,
        }
    }

    /// The EUD DHCP pool `10.73.N.100–199` (04 §9).
    #[must_use]
    pub const fn eud_dhcp_pool(self) -> DhcpPool {
        DhcpPool { node: self }
    }
}
