// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a frame is (ADR-112, ADR-113), from its 802.11 header (9.2.4), which stays in the clear:
//! CCMP encrypts a data frame's body alone (12.5.3), and [`super::payload`] tells a data frame by
//! what its body carries.

use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

/// Frame control (9.2.4.1): the type and subtype in its first byte.
const TYPE_MASK: u8 = 0b0000_1100;
const MANAGEMENT: u8 = 0b0000_0000;
const DATA: u8 = 0b0000_1000;
const SUBTYPE_SHIFT: u8 = 4;
/// Management subtypes (Table 9-1).
const BEACON: u8 = 8;
const AUTHENTICATION: u8 = 11;
const ACTION: u8 = 13;
/// A data subtype with this bit carries no data: Null and `QoS` Null.
const NO_DATA: u8 = 0b0100;
/// The first address, the receiver's (9.3.3.2), and its group bit.
const RECEIVER: std::ops::Range<usize> = 4..10;
const GROUP: u8 = 0x01;
/// A management frame's body after its 24-byte header: an action frame's category (9.4.1.11).
const ACTION_CATEGORY: usize = 24;
/// The self-protected category: mesh peering and its group key (Table 9-51).
const SELF_PROTECTED: u8 = 15;

/// What a frame's airtime counts as. The text form is `airtime.csv`'s.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Display,
    EnumString,
    IntoStaticStr,
    VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub(crate) enum Category {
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
    /// The gossip (04 §14), in any batman-adv packet.
    #[strum(to_string = "gossip")]
    Gossip,
    /// A batman-adv broadcast: each of its 3 sends on a wireless interface.
    #[strum(to_string = "flood")]
    Flood,
    /// A packet to a group: batman-adv's multicast packet, or a unicast copy of one.
    #[strum(to_string = "multicast")]
    Multicast,
    /// A packet to one station: batman-adv's unicast packets and their fragments.
    #[strum(to_string = "data")]
    Data,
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

impl TextForm for Category {
    const WHAT: &'static str = "airtime category";
}

/// The share of a band's airtime a category counts in (ADR-113): `channel.csv`'s.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Share {
    /// Control traffic (REQ-NET-06): beacons and peering, ELP and its probes, OGMs, gossip.
    Control,
    /// batman-adv's floods, beside the control share (T11).
    Flood,
    /// The rest.
    Rest,
}

impl Category {
    /// The share the category counts in.
    #[must_use]
    pub(crate) const fn share(self) -> Share {
        match self {
            Self::Beacon
            | Self::Peering
            | Self::Elp
            | Self::ElpProbe
            | Self::Ogm
            | Self::Gossip => Share::Control,
            Self::Flood => Share::Flood,
            Self::Management
            | Self::Multicast
            | Self::Data
            | Self::BatmanOther
            | Self::NonBatman
            | Self::Undecrypted
            | Self::Other => Share::Rest,
        }
    }
}

/// What a frame's header tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The frame's category.
    Known(Category),
    /// A data frame with data: its body tells its category ([`super::payload`]).
    Data,
}

/// What a frame's header tells, and whether its receiver acknowledges it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Frame {
    /// Its category, or that its body tells it.
    pub(crate) kind: Kind,
    /// Whether it is a management or data frame to one station: one its receiver acknowledges.
    pub(crate) acknowledged: bool,
}

/// A frame whose header is not all there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{0} bytes: no whole header")]
pub(crate) struct ShortFrame(pub(crate) usize);

/// The frame whose first bytes are `prefix`.
///
/// # Errors
/// [`ShortFrame`] for fewer bytes than its header needs: the receiver, and an action frame's
/// category.
pub(crate) fn classify(prefix: &[u8]) -> Result<Frame, ShortFrame> {
    let short = ShortFrame(prefix.len());
    let control = *prefix.first().ok_or(short)?;
    let receiver = prefix.get(RECEIVER).ok_or(short)?;
    let individual = receiver.first().is_some_and(|first| first & GROUP == 0);
    let subtype = control >> SUBTYPE_SHIFT;
    let (kind, acknowledged) = match control & TYPE_MASK {
        MANAGEMENT => {
            let category = match subtype {
                BEACON => Category::Beacon,
                AUTHENTICATION => Category::Peering,
                ACTION if *prefix.get(ACTION_CATEGORY).ok_or(short)? == SELF_PROTECTED => {
                    Category::Peering
                }
                _ => Category::Management,
            };
            (Kind::Known(category), individual)
        }
        DATA if subtype & NO_DATA != 0 => (Kind::Known(Category::Other), individual),
        DATA => (Kind::Data, individual),
        // Control and extension frames.
        _ => (Kind::Known(Category::Other), false),
    };
    Ok(Frame { kind, acknowledged })
}

#[cfg(test)]
mod tests;
