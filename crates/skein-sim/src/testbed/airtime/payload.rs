// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a data frame carries (ADR-113), from its first bytes, layer by layer:
//! - its 802.11 header (9.2.4, 9.3.2.1): the receiver and transmitter, the TID, whether it is an
//!   A-MSDU and has the mesh's Mesh Control, and its body, in the clear or after a CCMP header;
//! - in its plaintext ([`super::ccmp`] decrypts it): the Mesh Control field (9.2.4.7.3), LLC/SNAP
//!   and the `EtherType`, batman-adv's for its packets (`batadv_packet.h`);
//! - in batman-adv's packet, the Ethernet frame it carries, as far as the gossip's UDP port.
//!
//! A frame whose plaintext does not start with Mesh Control and LLC/SNAP was decrypted with the
//! wrong key: 48 bits of LLC/SNAP make the check.

use std::net::Ipv4Addr;

use skein_common::identity::MacAddress;
use thiserror::Error;

use super::ccmp::{CCMP_HEADER, CcmpHeader, NoCcmpHeader, Priority};
use super::frame::Category;

/// Frame control's second byte (9.2.4.1): To DS, From DS, Protected Frame, +HTC/Order.
const TO_DS: u8 = 1 << 0;
const FROM_DS: u8 = 1 << 1;
const PROTECTED: u8 = 1 << 6;
const ORDER: u8 = 1 << 7;
/// A data subtype with this bit has `QoS` Control (Table 9-1).
const QOS: u8 = 0b1000;
const SUBTYPE_SHIFT: u8 = 4;
/// The data header (9.3.2.1): 24 bytes; Address 4 when both DS bits are set; `QoS` Control; an HT
/// Control field in a `QoS` data frame with +HTC set.
const HEADER: usize = 24;
const ADDRESS: usize = 6;
const QOS_CONTROL: usize = 2;
const HT_CONTROL: usize = 4;
/// `QoS` Control (9.2.4.5): A-MSDU Present (bit 7), Mesh Control Present (bit 8).
const AMSDU_PRESENT: u8 = 1 << 7;
const MESH_CONTROL_PRESENT: u8 = 1 << 0;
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
/// batman-adv's `EtherType` (`ETH_P_BATMAN`).
const BATMAN: u16 = 0x4305;
/// batman-adv's packet types and the bytes before the Ethernet frame each carries
/// (`batadv_packet.h`, batman-adv 2026.4).
const IV_OGM: u8 = 0x00;
const BCAST: u8 = 0x01;
const BCAST_HEADER: usize = 14;
const ELP: u8 = 0x03;
const OGM2: u8 = 0x04;
const MCAST: u8 = 0x05;
/// The multicast packet's header: its TVLVs' length at bytes 4 and 5, then the TVLVs.
const MCAST_HEADER: usize = 6;
const MCAST_TVLV_LENGTH: usize = 4;
const UNICAST: u8 = 0x40;
const UNICAST_HEADER: usize = 10;
const UNICAST_FRAG: u8 = 0x41;
const UNICAST_4ADDR: u8 = 0x42;
/// The 4-address packet's subtype, at byte 16; user data (`BATADV_P_DATA`) follows its 18 bytes.
const UNICAST_4ADDR_SUBTYPE: usize = 16;
const UNICAST_4ADDR_HEADER: usize = 18;
const P_DATA: u8 = 0x01;
/// An Ethernet header: destination, source and `EtherType`; a VLAN tag adds 4 bytes.
const ETHERNET_HEADER: usize = 14;
const VLAN: u16 = 0x8100;
const VLAN_TAG: usize = 4;
const IPV4: u16 = 0x0800;
/// IPv4 (RFC 791): its version and header length, the protocol at byte 9, the destination at 16.
const IPV4_PROTOCOL: usize = 9;
const IPV4_DESTINATION: usize = 16;
const UDP: u8 = 17;
/// The UDP destination port, after the source port.
const UDP_DESTINATION: std::ops::Range<usize> = 2..4;
/// The gossip's group (04 §9, §14).
pub(crate) const GOSSIP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 73, 0, 1);
/// The gossip's UDP port (04 §9, §14).
pub(crate) const GOSSIP_PORT: u16 = 7373;

/// A data frame with data, by its first bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DataFrame<'p> {
    /// Its receiver: one station, or a group.
    pub(crate) receiver: MacAddress,
    /// Its transmitter, the second address: the nonce's.
    pub(crate) transmitter: MacAddress,
    /// Its priority, the nonce's.
    pub(crate) priority: Priority,
    /// How its MSDUs are carried.
    pub(crate) msdus: Msdus,
    /// Whether it carries the mesh's Mesh Control: a mesh BSS's data frames do.
    pub(crate) mesh: Mesh,
    /// Its body.
    pub(crate) body: Body<'p>,
}

/// How a frame's MSDUs are carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Msdus {
    /// One MSDU.
    One,
    /// An A-MSDU: its first subframe is read.
    Aggregate,
}

/// Whether a frame's MSDUs start with Mesh Control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mesh {
    /// A mesh BSS's frame.
    Control,
    /// Any other.
    None,
}

/// A frame's body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Body<'p> {
    /// In the clear: an open mesh's.
    Clear(&'p [u8]),
    /// Protected by CCMP.
    Protected {
        /// Its CCMP header.
        ccmp: CcmpHeader,
        /// The ciphertext's first bytes.
        ciphertext: &'p [u8],
    },
}

/// A data frame whose headers are not all in its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum NoDataHeader {
    /// Too few bytes for its 802.11 header.
    #[error("{0} bytes: no whole data header")]
    Short(usize),
    /// A protected frame without its CCMP header.
    #[error("a protected data frame")]
    Ccmp(#[from] NoCcmpHeader),
}

impl NoDataHeader {
    /// A stable label for logs.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Short(_) => "data-short",
            Self::Ccmp(_) => "data-ccmp",
        }
    }
}

impl<'p> DataFrame<'p> {
    /// The data frame whose first bytes are `prefix`.
    ///
    /// # Errors
    /// [`NoDataHeader`] for fewer bytes than its header takes, or a protected frame without its
    /// CCMP header.
    pub(crate) fn parse(prefix: &'p [u8]) -> Result<Self, NoDataHeader> {
        let short = NoDataHeader::Short(prefix.len());
        let (&[control, flags], _) = prefix.split_first_chunk::<2>().ok_or(short)?;
        let address = |at: usize| {
            prefix
                .get(at..at.saturating_add(ADDRESS))
                .and_then(|octets| <[u8; ADDRESS]>::try_from(octets).ok())
                .map(MacAddress::new)
                .ok_or(short)
        };
        let receiver = address(4)?;
        let transmitter = address(10)?;
        let mut length = HEADER;
        if flags & (TO_DS | FROM_DS) == TO_DS | FROM_DS {
            length = length.saturating_add(ADDRESS);
        }
        let (priority, msdus, mesh) = if (control >> SUBTYPE_SHIFT) & QOS == 0 {
            (Priority::NONE, Msdus::One, Mesh::None)
        } else {
            let &[first, second] = prefix
                .get(length..length.saturating_add(QOS_CONTROL))
                .and_then(|qos| qos.first_chunk::<2>())
                .ok_or(short)?;
            length = length.saturating_add(QOS_CONTROL);
            if flags & ORDER != 0 {
                length = length.saturating_add(HT_CONTROL);
            }
            (
                Priority::of_qos_control(first),
                if first & AMSDU_PRESENT == 0 {
                    Msdus::One
                } else {
                    Msdus::Aggregate
                },
                if second & MESH_CONTROL_PRESENT == 0 {
                    Mesh::None
                } else {
                    Mesh::Control
                },
            )
        };
        let rest = prefix.get(length..).ok_or(short)?;
        let body = if flags & PROTECTED == 0 {
            Body::Clear(rest)
        } else {
            Body::Protected {
                ccmp: CcmpHeader::parse(rest)?,
                ciphertext: rest.get(CCMP_HEADER..).unwrap_or_default(),
            }
        };
        Ok(Self {
            receiver,
            transmitter,
            priority,
            msdus,
            mesh,
            body,
        })
    }
}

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
        Some(UNICAST_FRAG) => Packet::Unicast(Inner::Unseen),
        Some(UNICAST_4ADDR) => match packet.get(UNICAST_4ADDR_SUBTYPE).copied() {
            Some(P_DATA) => Packet::Unicast(carried(UNICAST_4ADDR_HEADER)),
            Some(_) | None => Packet::Other,
        },
        Some(_) | None => Packet::Other,
    }
}

/// The Ethernet frame whose first bytes are `frame`.
fn inner(frame: &[u8]) -> Inner {
    let Some(destination) = frame.first() else {
        return Inner::Unseen;
    };
    if destination & 1 == 0 {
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
pub(crate) fn category(payload: Payload, receiver: MacAddress) -> Category {
    let group = receiver
        .octets()
        .first()
        .is_some_and(|first| first & 1 != 0);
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
        Payload::Batman(
            Packet::Multicast(Inner::Group | Inner::Individual | Inner::Unseen)
            | Packet::Unicast(Inner::Group),
        ) => Category::Multicast,
        Payload::Batman(Packet::Unicast(Inner::Individual | Inner::Unseen)) => Category::Data,
        Payload::Batman(Packet::Other) => Category::BatmanOther,
    }
}

#[cfg(test)]
mod tests;
