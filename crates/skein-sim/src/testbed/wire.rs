// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Ethernet, 802.1Q, IPv4 and UDP headers skein-sim reads and writes (ADR-138): each a
//! `#[repr(C)]` struct of bytes and network-order fields that zerocopy casts from the first bytes
//! of a frame or a packet, and to bytes, so no offset is counted by hand and no read goes past the
//! bytes there are. Its users (ADR-138 item 1):
//! - the airtime classifier (ADR-113), through [`udp_destination`]: where the UDP datagram of an
//!   Ethernet frame goes, as soon as UDP's ports are there; not a fragment's (#550), as a later
//!   one's bytes where the ports would be are its payload's;
//! - the packet-socket reader (ADR-121), through [`udp_datagram`]: an IPv4 packet's whole UDP
//!   datagram, not a fragment's;
//! - the ARP announcer (ADR-132), which builds its frame with [`Ethernet`].
//!
//! Each size and offset is a constant whose doc comment starts with its C expression in the
//! kernel's uapi headers (`linux/if_ether.h`, `linux/ip.h`, `linux/udp.h`, `linux/in.h`), which
//! `checks.header-numbers` asserts against the pinned kernel's; each struct's layout is asserted
//! against those constants when the crate compiles. A struct that differs from the kernel's fails
//! the build or the check. What the uapi headers do not name keeps its standard's: the 802.1Q tag,
//! IPv4's version and header length, a fragment's bits.

use std::mem::{offset_of, size_of};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::ops::Range;

use zerocopy::byteorder::network_endian::U16;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout, Unaligned};

/// `ETH_ALEN`: an Ethernet address's bytes, as any IEEE 802 MAC address's.
pub(crate) const ETH_ALEN: usize = 6;
/// `sizeof(struct ethhdr)`: an Ethernet header, its destination, source and `EtherType`.
const ETHERNET_HEADER: usize = 14;
/// `offsetof(struct ethhdr, h_proto)`: the `EtherType`, after the two addresses.
const ETHERNET_ETHERTYPE: usize = 12;
/// `ETH_P_8021Q`: an 802.1Q tag's `EtherType`.
const VLAN: u16 = 0x8100;
/// `ETH_P_IP`: IPv4's `EtherType`.
pub(crate) const IPV4: u16 = 0x0800;
/// An 802.1Q tag (IEEE 802.1Q 9.3): its tag control information, then the `EtherType` it tags.
/// The kernel's `VLAN_HLEN` and `struct vlan_hdr` are its own (`include/linux/if_vlan.h`), not
/// uapi.
const VLAN_TAG: usize = 4;
/// `IPVERSION`: IPv4's version.
const IPVERSION: u8 = 4;
/// `sizeof(struct iphdr)`: an IPv4 header without options, the shortest.
pub(crate) const IPV4_HEADER: usize = 20;
/// `offsetof(struct iphdr, tot_len)`: the packet's total length, its header's and payload's.
const IPV4_TOTAL_LENGTH: usize = 2;
/// `offsetof(struct iphdr, frag_off)`: the flags and the fragment offset.
const IPV4_FRAGMENT: usize = 6;
/// `offsetof(struct iphdr, protocol)`: the protocol of the payload.
const IPV4_PROTOCOL: usize = 9;
/// `offsetof(struct iphdr, saddr)`: the source address.
const IPV4_SOURCE: usize = 12;
/// `offsetof(struct iphdr, daddr)`: the destination address.
const IPV4_DESTINATION: usize = 16;
/// `sizeof(struct in_addr)`: an IPv4 address's bytes.
pub(crate) const IN_ADDR: usize = 4;
/// The first byte of an IPv4 header (RFC 791 §3.1): the version in its upper four bits, the
/// header's length in 32-bit words in its lower four. `struct iphdr` declares them as the bitfields
/// `version` and `ihl`, which have no offset to cite.
const VERSION_SHIFT: u8 = 4;
const IHL: u8 = 0x0f;
/// The fragment offset and More Fragments in `frag_off` (RFC 791 §3.1): either makes a fragment.
/// The kernel's `IP_OFFSET` and `IP_MF` are its own (`include/net/ip.h`), not uapi.
const FRAGMENT: u16 = 0x3fff;
/// `IPPROTO_UDP`: UDP's IPv4 protocol number.
pub(crate) const IPPROTO_UDP: u8 = 17;
/// `sizeof(struct udphdr)`: a UDP header.
pub(crate) const UDP_HEADER: usize = 8;
/// `offsetof(struct udphdr, dest)`: the destination port, after the source port.
const UDP_DESTINATION: usize = 2;
/// `offsetof(struct udphdr, len)`: the datagram's length, its header's and payload's.
const UDP_LENGTH: usize = 4;

/// An Ethernet header (`struct ethhdr`).
#[derive(Debug, Clone, Copy, FromBytes, IntoBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
pub(crate) struct Ethernet {
    destination: [u8; ETH_ALEN],
    source: [u8; ETH_ALEN],
    ethertype: U16,
}

impl Ethernet {
    /// The header of a frame from `source` to `destination` that carries `ethertype`.
    #[must_use]
    pub(crate) const fn new(
        destination: [u8; ETH_ALEN],
        source: [u8; ETH_ALEN],
        ethertype: u16,
    ) -> Self {
        Self {
            destination,
            source,
            ethertype: U16::new(ethertype),
        }
    }
}

/// An 802.1Q tag: its tag control information, then the `EtherType` it tags.
#[derive(Debug, Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct VlanTag {
    _control: U16,
    ethertype: U16,
}

/// An IPv4 header without its options (`struct iphdr`).
#[derive(Debug, Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Ipv4 {
    version_ihl: u8,
    _tos: u8,
    total_length: U16,
    _id: U16,
    fragment: U16,
    _ttl: u8,
    protocol: u8,
    _checksum: U16,
    source: [u8; IN_ADDR],
    destination: [u8; IN_ADDR],
}

impl Ipv4 {
    const fn version(&self) -> u8 {
        self.version_ihl >> VERSION_SHIFT
    }

    /// The header's bytes, with its options.
    fn header_len(&self) -> usize {
        usize::from(self.version_ihl & IHL).saturating_mul(size_of::<u32>())
    }

    /// Whether it is a fragment: a later one, or the first of several.
    const fn is_fragment(&self) -> bool {
        self.fragment.get() & FRAGMENT != 0
    }
}

/// UDP's ports, the first half of its header: what a datagram's first bytes show of its
/// destination.
#[derive(Debug, Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct UdpPorts {
    _source: U16,
    destination: U16,
}

/// A UDP header (`struct udphdr`).
#[derive(Debug, Clone, Copy, FromBytes, KnownLayout, Immutable, Unaligned)]
#[repr(C)]
struct Udp {
    ports: UdpPorts,
    length: U16,
    _checksum: U16,
}

// Each struct is laid out as the kernel's: its size and offsets are the constants that
// `checks.header-numbers` asserts against the uapi headers.
const _: () = {
    assert!(size_of::<Ethernet>() == ETHERNET_HEADER);
    assert!(offset_of!(Ethernet, ethertype) == ETHERNET_ETHERTYPE);
    assert!(size_of::<VlanTag>() == VLAN_TAG);
    assert!(size_of::<Ipv4>() == IPV4_HEADER);
    assert!(offset_of!(Ipv4, total_length) == IPV4_TOTAL_LENGTH);
    assert!(offset_of!(Ipv4, fragment) == IPV4_FRAGMENT);
    assert!(offset_of!(Ipv4, protocol) == IPV4_PROTOCOL);
    assert!(offset_of!(Ipv4, source) == IPV4_SOURCE);
    assert!(offset_of!(Ipv4, destination) == IPV4_DESTINATION);
    assert!(size_of::<Udp>() == UDP_HEADER);
    assert!(offset_of!(Udp, ports.destination) == UDP_DESTINATION);
    assert!(offset_of!(Udp, length) == UDP_LENGTH);
};

/// Where the IPv4 UDP datagram an Ethernet frame carries goes, as far as the frame's first bytes
/// `frame` show it: past an 802.1Q tag if there is one, and as soon as UDP's ports are there, so
/// the rest of its header need not be. As for [`udp_datagram`], an IPv4 header shorter than
/// [`IPV4_HEADER`] has no UDP header after it, and a fragment is not read: a later one's bytes
/// where the ports would be are its payload's, and the first of several is refused too, as
/// [`udp_datagram`] refuses it, though its ports are real.
#[must_use]
pub(crate) fn udp_destination(frame: &[u8]) -> Option<SocketAddrV4> {
    let (ethernet, rest) = Ethernet::ref_from_prefix(frame).ok()?;
    let (ethertype, rest) = match ethernet.ethertype.get() {
        VLAN => {
            let (tag, rest) = VlanTag::ref_from_prefix(rest).ok()?;
            (tag.ethertype.get(), rest)
        }
        ethertype => (ethertype, rest),
    };
    if ethertype != IPV4 {
        return None;
    }
    let (ip, _) = Ipv4::ref_from_prefix(rest).ok()?;
    let header = ip.header_len();
    if ip.version() != IPVERSION
        || header < IPV4_HEADER
        || ip.protocol != IPPROTO_UDP
        || ip.is_fragment()
    {
        return None;
    }
    let (ports, _) = UdpPorts::ref_from_prefix(rest.get(header..)?).ok()?;
    Some(SocketAddrV4::new(
        Ipv4Addr::from(ip.destination),
        ports.destination.get(),
    ))
}

/// A UDP datagram of an IPv4 packet: its source, where it goes, and where its payload is in the
/// packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Datagram {
    /// Its source address.
    pub(crate) source: Ipv4Addr,
    /// Its destination address and port.
    pub(crate) destination: SocketAddrV4,
    /// Its payload's bytes in the packet.
    pub(crate) payload: Range<usize>,
}

/// The UDP datagram of `packet`, a whole IPv4 packet as a packet socket of IPv4 reads it, without a
/// link header: of version 4, with a header of at least [`IPV4_HEADER`] bytes, not a fragment,
/// whose bytes hold its total length, any after it being a frame's padding, and whose UDP length is
/// at least a header's and within the packet. Neither checksum is checked.
#[must_use]
pub(crate) fn udp_datagram(packet: &[u8]) -> Option<Datagram> {
    let (ip, _) = Ipv4::ref_from_prefix(packet).ok()?;
    let header = ip.header_len();
    if ip.version() != IPVERSION
        || header < IPV4_HEADER
        || ip.protocol != IPPROTO_UDP
        || ip.is_fragment()
    {
        return None;
    }
    let udp = packet.get(header..usize::from(ip.total_length.get()))?;
    let (udp_header, _) = Udp::ref_from_prefix(udp).ok()?;
    let length = usize::from(udp_header.length.get());
    if length < UDP_HEADER || length > udp.len() {
        return None;
    }
    Some(Datagram {
        source: Ipv4Addr::from(ip.source),
        destination: SocketAddrV4::new(
            Ipv4Addr::from(ip.destination),
            udp_header.ports.destination.get(),
        ),
        payload: header.checked_add(UDP_HEADER)?..header.checked_add(length)?,
    })
}

#[cfg(test)]
mod tests;
