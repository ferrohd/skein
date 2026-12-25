// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! MAC addresses and the deterministic Skein MACs `02:73:00:NN:00:XX` (04 §9).
//!
//! The text form is the kernel's (sysfs `address`, `iw`): six colon-separated pairs of hex
//! digits, printed in lower case, parsed in either case and nothing else. It is our own code
//! (ADR-081 item 1): the crates vetted in #223, `macaddr` 1.0.1, `eui48` 1.1.0, `mac_address` 1.2.2
//! and `advmac` 1.0.3, also accept `-` separators, Cisco dots or bare hex digits (`eui48` and
//! `mac_address` also a sign, `eui48` a non-hex digit) and print upper case or dashes.

use std::fmt;
use std::str::FromStr;

use strum::VariantArray;
use thiserror::Error;

use super::NodeId;
use crate::regulatory::Band;

/// First octet of every Skein MAC: locally administered (bit 1) unicast (bit 0 clear) (04 §9).
const SKEIN_OCTET_0: u8 = 0x02;
/// Second and third octets of every Skein MAC (04 §9).
const SKEIN_OCTET_1: u8 = 0x73;
const SKEIN_OCTET_2: u8 = 0x00;
/// Fifth octet of every Skein MAC (04 §9).
const SKEIN_OCTET_4: u8 = 0x00;
/// Individual/group bit: set for multicast (IEEE 802-2014 §8.2).
const GROUP_BIT: u8 = 0x01;
/// Universal/local bit: set for locally administered addresses (IEEE 802-2014 §8.2).
const LOCAL_BIT: u8 = 0x02;

/// Where the kernel lists the wiphys, one directory each, by name: the class `ieee80211`
/// (`ieee80211_class`, `net/wireless/sysfs.c`). The class is tagged by network namespace
/// (`wiphy_namespace`), so a sysfs mounted in a namespace lists that namespace's wiphys alone.
pub const WIPHYS_DIR: &str = "/sys/class/ieee80211";

/// The file of a wiphy's directory in [`WIPHYS_DIR`] that holds its permanent address: in the text
/// form [`MacAddress`] parses, then a newline (`SHOW_FMT(macaddress, "%pM", wiphy.perm_addr)`,
/// `net/wireless/sysfs.c`).
pub const WIPHY_PERMANENT_ADDRESS: &str = "macaddress";

/// A 48-bit MAC address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MacAddress([u8; 6]);

impl MacAddress {
    /// The address with these octets.
    #[must_use]
    pub const fn new(octets: [u8; 6]) -> Self {
        Self(octets)
    }

    /// The octets.
    #[must_use]
    pub const fn octets(self) -> [u8; 6] {
        self.0
    }

    /// Whether this is a group (multicast or broadcast) address.
    #[must_use]
    pub const fn is_multicast(self) -> bool {
        self.0[0] & GROUP_BIT != 0
    }

    /// Whether this address is locally administered rather than assigned by its manufacturer.
    #[must_use]
    pub const fn is_locally_administered(self) -> bool {
        self.0[0] & LOCAL_BIT != 0
    }

    /// The node and role of a Skein MAC; `None` for any other address.
    #[must_use]
    pub fn decode(self) -> Option<(NodeId, MacRole)> {
        let [
            SKEIN_OCTET_0,
            SKEIN_OCTET_1,
            SKEIN_OCTET_2,
            node,
            SKEIN_OCTET_4,
            suffix,
        ] = self.0
        else {
            return None;
        };
        Some((NodeId::new(node)?, MacRole::from_suffix(suffix)?))
    }
}

impl fmt::Display for MacAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [first, rest @ ..] = self.0;
        write!(f, "{first:02x}")?;
        rest.iter().try_for_each(|octet| write!(f, ":{octet:02x}"))
    }
}

/// Text that is not a MAC address `xx:xx:xx:xx:xx:xx`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("not a MAC address (xx:xx:xx:xx:xx:xx): {0:?}")]
pub struct MacParseError(String);

impl FromStr for MacAddress {
    type Err = MacParseError;

    /// Parses six colon-separated pairs of hex digits (either case).
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let error = || MacParseError(s.to_owned());
        let mut octets = [0u8; 6];
        let mut parts = s.split(':');
        for octet in &mut octets {
            // `from_str_radix` alone would also take a sign ("+4").
            let part = parts
                .next()
                .filter(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(error)?;
            #[expect(
                clippy::map_err_ignore,
                reason = "two hex digits always parse; the error names the text"
            )]
            let value = u8::from_str_radix(part, 16).map_err(|_| error())?;
            *octet = value;
        }
        match parts.next() {
            None => Ok(Self(octets)),
            Some(_) => Err(error()),
        }
    }
}

/// What a Skein MAC belongs to, encoded in its last octet (04 §9). `VariantArray` lists every role
/// for decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, VariantArray)]
pub enum MacRole {
    /// `mesh24`: also the batman-adv originator while `mesh24` is the primary hard interface.
    Mesh24,
    /// `mesh5`: the batman-adv originator if `mesh5` became primary.
    Mesh5,
    /// `bat0` and `br0`.
    Bridge,
    /// `usb0`, gadget (device) side.
    UsbDevice,
    /// `usb0`, EUD (host) side, when no EUI-48 EEPROM is fitted (ADR-070 D6).
    UsbHostFallback,
}

impl MacRole {
    /// The last octet of the role's MAC (04 §9): the only table of them, for encoding and decoding.
    #[must_use]
    pub const fn suffix(self) -> u8 {
        match self {
            Self::Mesh24 => 0x24,
            Self::Mesh5 => 0x05,
            Self::Bridge => 0x01,
            Self::UsbDevice => 0x0e,
            Self::UsbHostFallback => 0x0f,
        }
    }

    fn from_suffix(suffix: u8) -> Option<Self> {
        Self::VARIANTS
            .iter()
            .copied()
            .find(|role| role.suffix() == suffix)
    }

    /// The role of `band`'s mesh interface: `mesh24` or `mesh5`, named after its band (04 §4, §9).
    #[must_use]
    pub const fn mesh(band: Band) -> Self {
        match band {
            Band::Mesh24 => Self::Mesh24,
            Band::Mesh5 => Self::Mesh5,
        }
    }

    /// The band whose mesh interface has this role; `None` for the roles that belong to no band.
    #[must_use]
    pub const fn band(self) -> Option<Band> {
        match self {
            Self::Mesh24 => Some(Band::Mesh24),
            Self::Mesh5 => Some(Band::Mesh5),
            Self::Bridge | Self::UsbDevice | Self::UsbHostFallback => None,
        }
    }
}

impl NodeId {
    /// The node's MAC for `role`: `02:73:00:NN:00:XX` (04 §9).
    #[must_use]
    pub const fn mac(self, role: MacRole) -> MacAddress {
        MacAddress([
            SKEIN_OCTET_0,
            SKEIN_OCTET_1,
            SKEIN_OCTET_2,
            self.0,
            SKEIN_OCTET_4,
            role.suffix(),
        ])
    }

    /// The node behind a batman-adv originator (e.g. the selected gateway): either mesh MAC
    /// encodes N, so a change of primary interface does not break the mapping (04 §5, 07 §7.6).
    #[must_use]
    pub fn from_originator(originator: MacAddress) -> Option<Self> {
        match originator.decode()? {
            (node, MacRole::Mesh24 | MacRole::Mesh5) => Some(node),
            (_, MacRole::Bridge | MacRole::UsbDevice | MacRole::UsbHostFallback) => None,
        }
    }
}
