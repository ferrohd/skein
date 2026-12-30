// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a frame's airtime counts as, and the share of a band's airtime each category counts in
//! (ADR-112, ADR-113, ADR-134, ADR-172): the vocabulary of `airtime.csv` and `channel.csv`, which
//! a scenario's asserts name and the run's records hold. Below `scenario`, which names it, and
//! re-exported by `records`, whose path other crates take.

use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};

/// What a frame's airtime counts as (ADR-112, ADR-113, ADR-134, ADR-172). The text form is
/// `airtime.csv`'s `category`.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Deserialize)]
#[serde(try_from = "String")]
pub enum AirtimeCategory {
    /// A beacon.
    #[strum(to_string = "beacon")]
    Beacon,
    /// Mesh peering: SAE's authentication frames and the self-protected action frames (peering
    /// open, confirm and close, the mesh group key).
    #[strum(to_string = "peering")]
    Peering,
    /// Any other management frame.
    #[strum(to_string = "management")]
    Management,
    /// batman-adv's ELP to a group.
    #[strum(to_string = "elp")]
    Elp,
    /// batman-adv's ELP probe to one neighbour: an ELP padded to 200 bytes.
    #[strum(to_string = "elp-probe")]
    ElpProbe,
    /// batman-adv's originator messages.
    #[strum(to_string = "ogm")]
    Ogm,
    /// The gossip (04 §14) in batman-adv's multicast packet, with its destinations.
    #[strum(to_string = "gossip")]
    Gossip,
    /// A unicast copy of a gossip packet, one to each of its destinations.
    #[strum(to_string = "gossip-copy")]
    GossipCopy,
    /// The gossip in a batman-adv broadcast: each of its 3 sends on a wireless interface.
    #[strum(to_string = "gossip-flood")]
    GossipFlood,
    /// A batman-adv broadcast: each of its 3 sends on a wireless interface.
    #[strum(to_string = "flood")]
    Flood,
    /// A packet to a group in batman-adv's multicast packet, with its destinations.
    #[strum(to_string = "multicast")]
    Multicast,
    /// A unicast copy of a packet to a group, one to each of its destinations.
    #[strum(to_string = "multicast-copy")]
    MulticastCopy,
    /// A packet to one station: batman-adv's unicast packets.
    #[strum(to_string = "data")]
    Data,
    /// A fragment of a batman-adv unicast packet too large for its hop (`BATADV_UNICAST_FRAG`).
    #[strum(to_string = "fragment")]
    Fragment,
    /// Any other batman-adv packet: ICMP, unicast TVLVs (translation tables, roaming), DAT.
    #[strum(to_string = "batman-other")]
    BatmanOther,
    /// A data frame that is not batman-adv's: another `EtherType`.
    #[strum(to_string = "non-batman")]
    NonBatman,
    /// A protected data frame no key of its transmitter decrypts, or whose transmitter is no
    /// node's radio.
    #[strum(to_string = "undecrypted")]
    Undecrypted,
    /// A control frame, or a data frame without data.
    #[strum(to_string = "other")]
    Other,
}

impl TextForm for AirtimeCategory {
    const WHAT: &'static str = "airtime category";
}

impl TryFrom<String> for AirtimeCategory {
    type Error = UnknownName;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

/// The share of a band's airtime a category counts in (ADR-113): `channel.csv`'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AirtimeShare {
    /// Control traffic (REQ-NET-06): beacons and peering, ELP and its probes, OGMs, gossip in any
    /// batman-adv packet (ADR-172).
    Control,
    /// batman-adv's floods, beside the control share (T11).
    Flood,
    /// The rest.
    Rest,
}

impl AirtimeCategory {
    /// The share the category counts in.
    #[must_use]
    pub const fn share(self) -> AirtimeShare {
        match self {
            Self::Beacon
            | Self::Peering
            | Self::Elp
            | Self::ElpProbe
            | Self::Ogm
            | Self::Gossip
            | Self::GossipCopy
            | Self::GossipFlood => AirtimeShare::Control,
            Self::Flood => AirtimeShare::Flood,
            Self::Management
            | Self::Multicast
            | Self::MulticastCopy
            | Self::Data
            | Self::Fragment
            | Self::BatmanOther
            | Self::NonBatman
            | Self::Undecrypted
            | Self::Other => AirtimeShare::Rest,
        }
    }
}
