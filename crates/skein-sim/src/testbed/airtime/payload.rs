// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a data frame carries (ADR-113), from the first bytes of its body, layer by layer:
//! - in its plaintext ([`super::ccmp`] decrypts it): the Mesh Control field (9.2.4.7.3), LLC/SNAP
//!   and the `EtherType`, batman-adv's for its packets (`batadv_packet.h`);
//! - in batman-adv's packet, the Ethernet frame it carries, as far as the gossip's UDP port, which
//!   [`wire::udp_destination`] reads (ADR-138).
//!
//! The numbers from C headers, batman-adv's and the kernel's `if_ether.h`, are each a constant
//! whose doc comment starts with its C name, or, for the sizes of batman-adv's packet headers and
//! the offsets in them, with its `sizeof` or `offsetof`, asserted against the pinned headers by
//! `checks.header-numbers`.
//!
//! Its 802.11 header is [`super::frame`]'s. A frame whose plaintext does not start with Mesh
//! Control and LLC/SNAP was decrypted with the wrong key: 48 bits of LLC/SNAP make the check.

use std::net::{Ipv4Addr, SocketAddrV4};

use skein_common::identity::MacAddress;
use thiserror::Error;

use super::frame::{Addressing, Category, Mesh, Msdus};
use crate::testbed::wire::{self, ETH_ALEN};

/// An A-MSDU subframe's header (9.3.2.2.2): DA, SA and Length.
const SUBFRAME_HEADER: usize = 14;
/// The Mesh Control field (9.2.4.7.3): Mesh Flags, Mesh TTL, Mesh Sequence Number, then the
/// addresses its Address Extension Mode says: 0, 1 or 2, each of [`ETH_ALEN`] bytes.
const MESH_CONTROL: usize = 6;
const ADDRESS_EXTENSION: u8 = 0b11;
const MESH_FLAGS_RESERVED: u8 = !ADDRESS_EXTENSION;
/// LLC/SNAP of an `EtherType` (RFC 1042): AA-AA-03 and OUI 00-00-00.
const SNAP: [u8; 6] = [0xaa, 0xaa, 0x03, 0, 0, 0];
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
/// The gossip's group (04 §9, §14).
pub(crate) const GOSSIP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 73, 0, 1);
/// The gossip's UDP port (04 §9, §14).
pub(crate) const GOSSIP_PORT: u16 = 7373;
/// Where the gossip goes: its group and port.
const GOSSIP: SocketAddrV4 = SocketAddrV4::new(GOSSIP_GROUP, GOSSIP_PORT);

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
            .saturating_add(ETH_ALEN.saturating_mul(usize::from(extension)));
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
    let Some((&destination, _)) = frame.split_first_chunk::<ETH_ALEN>() else {
        return Inner::Unseen;
    };
    if !MacAddress::new(destination).is_multicast() {
        return Inner::Individual;
    }
    // IPv4 UDP to the gossip's group and port, as far as the frame's first bytes show.
    if wire::udp_destination(frame) == Some(GOSSIP) {
        Inner::Gossip
    } else {
        Inner::Group
    }
}

/// The category of a data frame, addressed as `addressing` says, that carries `payload`.
#[must_use]
pub(crate) const fn category(payload: Payload, addressing: Addressing) -> Category {
    match payload {
        Payload::Other => Category::NonBatman,
        Payload::Batman(Packet::Elp) => match addressing {
            Addressing::Group => Category::Elp,
            Addressing::Individual => Category::ElpProbe,
        },
        Payload::Batman(Packet::Ogm) => Category::Ogm,
        Payload::Batman(Packet::Multicast(Inner::Gossip)) => Category::Gossip,
        Payload::Batman(Packet::Unicast(Inner::Gossip)) => Category::GossipCopy,
        Payload::Batman(Packet::Broadcast(Inner::Gossip)) => Category::GossipFlood,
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
