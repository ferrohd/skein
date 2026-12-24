// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a data frame carries (ADR-113), from the first bytes of its body, layer by layer:
//! - in its plaintext ([`super::ccmp`] decrypts it): the Mesh Control field (9.2.4.7.3), LLC/SNAP
//!   and the `EtherType`, batman-adv's for its packets (`batadv_packet.h`);
//! - in batman-adv's packet, the Ethernet frame it carries, as far as the gossip's UDP port.
//!
//! The numbers from C headers, batman-adv's and the kernel's `if_ether.h` and `in.h`, are each a
//! constant whose doc comment starts with its C name, or, for the sizes of batman-adv's packet
//! headers and the offsets in them, with its `sizeof` or `offsetof`, asserted against the pinned
//! headers by `checks.header-numbers`.
//!
//! Its 802.11 header is [`super::frame`]'s. A frame whose plaintext does not start with Mesh
//! Control and LLC/SNAP was decrypted with the wrong key: 48 bits of LLC/SNAP make the check.

use std::net::Ipv4Addr;

use skein_common::identity::MacAddress;
use thiserror::Error;

use super::frame::{Category, Mesh, Msdus};

/// A MAC address (bytes).
const ADDRESS: usize = 6;
/// An A-MSDU subframe's header (9.3.2.2.2): DA, SA and Length.
const SUBFRAME_HEADER: usize = 14;
/// The Mesh Control field (9.2.4.7.3): Mesh Flags, Mesh TTL, Mesh Sequence Number, then the
/// addresses its Address Extension Mode says: 0, 1 or 2.
const MESH_CONTROL: usize = 6;
const ADDRESS_EXTENSION: u8 = 0b11;
const MESH_FLAGS_RESERVED: u8 = !ADDRESS_EXTENSION;
/// LLC/SNAP of an `EtherType` (RFC 1042): AA-AA-03 and OUI 00-00-00.
const SNAP: [u8; 6] = [0xaa, 0xaa, 0x03, 0, 0, 0];
const ETHERTYPE: usize = 2;
/// `ETH_P_BATMAN`: batman-adv's `EtherType`.
const BATMAN: u16 = 0x4305;
// batman-adv's packet types and the bytes before the Ethernet frame each carries
// (`batadv_packet.h`, batman-adv 2026.4).
/// `BATADV_IV_OGM`: B.A.T.M.A.N. IV's originator message.
const IV_OGM: u8 = 0x00;
/// `BATADV_BCAST`: a broadcast packet.
const BCAST: u8 = 0x01;
/// `sizeof(struct batadv_bcast_packet)`: the broadcast packet's header.
const BCAST_HEADER: usize = 14;
/// `BATADV_ELP`: B.A.T.M.A.N. V's echo location packet.
const ELP: u8 = 0x03;
/// `BATADV_OGM2`: B.A.T.M.A.N. V's originator message.
const OGM2: u8 = 0x04;
/// `BATADV_MCAST`: a multicast packet, to several destinations.
const MCAST: u8 = 0x05;
/// `sizeof(struct batadv_mcast_packet)`: the multicast packet's header, which its TVLVs follow.
const MCAST_HEADER: usize = 6;
/// `offsetof(struct batadv_mcast_packet, tvlv_len)`: the TVLVs' length, at bytes 4 and 5.
const MCAST_TVLV_LENGTH: usize = 4;
/// `BATADV_UNICAST`: a unicast packet.
const UNICAST: u8 = 0x40;
/// `sizeof(struct batadv_unicast_packet)`: the unicast packet's header.
const UNICAST_HEADER: usize = 10;
/// `BATADV_UNICAST_FRAG`: a fragment of a unicast packet.
const UNICAST_FRAG: u8 = 0x41;
/// `BATADV_UNICAST_4ADDR`: a unicast packet with its sender's originator address.
const UNICAST_4ADDR: u8 = 0x42;
/// `offsetof(struct batadv_unicast_4addr_packet, subtype)`: the 4-address packet's subtype.
const UNICAST_4ADDR_SUBTYPE: usize = 16;
/// `sizeof(struct batadv_unicast_4addr_packet)`: the 4-address packet's header, which user data
/// (`BATADV_P_DATA`) follows.
const UNICAST_4ADDR_HEADER: usize = 18;
/// `BATADV_P_DATA`: the 4-address packet's subtype of user data.
const P_DATA: u8 = 0x01;
/// An Ethernet header: destination, source and `EtherType`; a VLAN tag adds 4 bytes.
const ETHERNET_HEADER: usize = 14;
/// `ETH_P_8021Q`: an 802.1Q VLAN tag's `EtherType`.
const VLAN: u16 = 0x8100;
const VLAN_TAG: usize = 4;
/// `ETH_P_IP`: IPv4's `EtherType`.
const IPV4: u16 = 0x0800;
/// IPv4 (RFC 791): its version and header length, the protocol at byte 9, the destination at 16.
const IPV4_PROTOCOL: usize = 9;
const IPV4_DESTINATION: usize = 16;
/// `IPPROTO_UDP`: UDP's IPv4 protocol number.
const UDP: u8 = 17;
/// The UDP destination port, after the source port.
const UDP_DESTINATION: std::ops::Range<usize> = 2..4;
/// The gossip's group (04 §9, §14).
pub(crate) const GOSSIP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 73, 0, 1);
/// The gossip's UDP port (04 §9, §14).
pub(crate) const GOSSIP_PORT: u16 = 7373;

/// What a frame's plaintext carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Payload {
    /// A batman-adv packet.
    Batman(Packet),
    /// Something else: another `EtherType`, as IPv6 sent on a mesh interface itself.
    Other,
}

/// A batman-adv packet, by its type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Packet {
    /// An ELP packet: to a group, ELP; to one neighbour, a probe padded to 200 bytes.
    Elp,
    /// An originator message: batman V's OGM2, or IV's OGM.
    Ogm,
    /// A broadcast, flooded and sent 3 times on a wireless interface.
    Broadcast(Inner),
    /// A multicast packet, with its list of destinations.
    Multicast(Inner),
    /// A unicast packet with user data: of one destination, or a copy of a multicast packet.
    Unicast(Inner),
    /// A fragment of a unicast packet, whose first bytes need not be the packet's.
    Fragment,
    /// Any other: ICMP, unicast TVLVs (translation tables, roaming), DAT, network coding.
    Other,
}

/// The Ethernet frame a batman-adv packet carries, as far as its first bytes show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Inner {
    /// UDP to the gossip's group and port.
    Gossip,
    /// Any other frame to a group.
    Group,
    /// A frame to one station.
    Individual,
    /// Past the first bytes.
    Unseen,
}

/// A plaintext that does not start as a mesh frame's: the wrong key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a plaintext without its mesh control and LLC/SNAP")]
pub(crate) struct NotPlaintext;

/// What the plaintext `plain` of a frame whose MSDUs are carried as `msdus`, `mesh`'s, carries.
///
/// # Errors
/// [`NotPlaintext`] when it does not start with Mesh Control (if `mesh`) and LLC/SNAP: decrypted
/// with the wrong key, or too short to tell.
pub(crate) fn parse(plain: &[u8], msdus: Msdus, mesh: Mesh) -> Result<Payload, NotPlaintext> {
    let mut at = match msdus {
        Msdus::One => 0,
        Msdus::Aggregate => SUBFRAME_HEADER,
    };
    if mesh == Mesh::Control {
        let flags = *plain.get(at).ok_or(NotPlaintext)?;
        let extension = flags & ADDRESS_EXTENSION;
        if flags & MESH_FLAGS_RESERVED != 0 || extension == ADDRESS_EXTENSION {
            return Err(NotPlaintext);
        }
        at = at
            .saturating_add(MESH_CONTROL)
            .saturating_add(ADDRESS.saturating_mul(usize::from(extension)));
    }
    let snap = plain.get(at..).ok_or(NotPlaintext)?;
    let Some((&[aa, aa_, ui, oui0, oui1, oui2, high, low], packet)) = snap.split_first_chunk::<8>()
    else {
        return Err(NotPlaintext);
    };
    if [aa, aa_, ui, oui0, oui1, oui2] != SNAP {
        return Err(NotPlaintext);
    }
    if u16::from_be_bytes([high, low]) != BATMAN {
        return Ok(Payload::Other);
    }
    Ok(Payload::Batman(batman(packet)))
}

/// The batman-adv packet `packet` starts with.
fn batman(packet: &[u8]) -> Packet {
    let carried = |header: usize| inner(packet.get(header..).unwrap_or_default());
    match packet.first().copied() {
        Some(ELP) => Packet::Elp,
        Some(IV_OGM | OGM2) => Packet::Ogm,
        Some(BCAST) => Packet::Broadcast(carried(BCAST_HEADER)),
        Some(MCAST) => Packet::Multicast(
            packet
                .get(MCAST_TVLV_LENGTH..MCAST_HEADER)
                .and_then(|length| length.first_chunk::<2>())
                .map_or(Inner::Unseen, |&length| {
                    carried(MCAST_HEADER.saturating_add(usize::from(u16::from_be_bytes(length))))
                }),
        ),
        Some(UNICAST) => Packet::Unicast(carried(UNICAST_HEADER)),
        Some(UNICAST_FRAG) => Packet::Fragment,
        Some(UNICAST_4ADDR) => match packet.get(UNICAST_4ADDR_SUBTYPE).copied() {
            Some(P_DATA) => Packet::Unicast(carried(UNICAST_4ADDR_HEADER)),
            Some(_) | None => Packet::Other,
        },
        Some(_) | None => Packet::Other,
    }
}

/// The Ethernet frame whose first bytes are `frame`.
fn inner(frame: &[u8]) -> Inner {
    let Some((&destination, _)) = frame.split_first_chunk::<ADDRESS>() else {
        return Inner::Unseen;
    };
    if !MacAddress::new(destination).is_multicast() {
        return Inner::Individual;
    }
    if is_gossip(frame) {
        Inner::Gossip
    } else {
        Inner::Group
    }
}

/// Whether `frame` is IPv4 UDP to the gossip's group and port, as far as its first bytes show.
fn is_gossip(frame: &[u8]) -> bool {
    let ethertype = |at: usize| {
        frame
            .get(at..at.saturating_add(ETHERTYPE))
            .and_then(|bytes| bytes.first_chunk::<2>())
            .map(|&bytes| u16::from_be_bytes(bytes))
    };
    let mut at = ETHERNET_HEADER.saturating_sub(ETHERTYPE);
    if ethertype(at) == Some(VLAN) {
        at = at.saturating_add(VLAN_TAG);
    }
    if ethertype(at) != Some(IPV4) {
        return false;
    }
    let Some(ip) = frame.get(at.saturating_add(ETHERTYPE)..) else {
        return false;
    };
    let Some(&version_length) = ip.first() else {
        return false;
    };
    let header = usize::from(version_length & 0x0f).saturating_mul(4);
    let destination = ip
        .get(IPV4_DESTINATION..IPV4_DESTINATION.saturating_add(4))
        .and_then(|bytes| bytes.first_chunk::<4>())
        .map(|&octets| Ipv4Addr::from(octets));
    let port = ip
        .get(
            header.saturating_add(UDP_DESTINATION.start)
                ..header.saturating_add(UDP_DESTINATION.end),
        )
        .and_then(|bytes| bytes.first_chunk::<2>())
        .map(|&bytes| u16::from_be_bytes(bytes));
    version_length >> 4 == 4
        && ip.get(IPV4_PROTOCOL) == Some(&UDP)
        && destination == Some(GOSSIP_GROUP)
        && port == Some(GOSSIP_PORT)
}

/// The category of a data frame to `receiver` that carries `payload`.
#[must_use]
pub(crate) const fn category(payload: Payload, receiver: MacAddress) -> Category {
    let group = receiver.is_multicast();
    match payload {
        Payload::Other => Category::NonBatman,
        Payload::Batman(Packet::Elp) if group => Category::Elp,
        Payload::Batman(Packet::Elp) => Category::ElpProbe,
        Payload::Batman(Packet::Ogm) => Category::Ogm,
        Payload::Batman(
            Packet::Broadcast(Inner::Gossip)
            | Packet::Multicast(Inner::Gossip)
            | Packet::Unicast(Inner::Gossip),
        ) => Category::Gossip,
        Payload::Batman(Packet::Broadcast(Inner::Group | Inner::Individual | Inner::Unseen)) => {
            Category::Flood
        }
        Payload::Batman(Packet::Multicast(Inner::Group | Inner::Individual | Inner::Unseen)) => {
            Category::Multicast
        }
        Payload::Batman(Packet::Unicast(Inner::Group)) => Category::MulticastCopy,
        Payload::Batman(Packet::Unicast(Inner::Individual | Inner::Unseen)) => Category::Data,
        Payload::Batman(Packet::Fragment) => Category::Fragment,
        Payload::Batman(Packet::Other) => Category::BatmanOther,
    }
}

#[cfg(test)]
mod tests;
