// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a frame is (ADR-112, ADR-113), from its 802.11 header (9.2.4), which stays in the clear:
//! CCMP encrypts a data frame's body alone (12.5.3). The header is read once, here: frame control
//! and the receiver, and for a data frame with data the rest of it, its [`DataFrame`]: the
//! transmitter, the TID, whether it is an A-MSDU and has the mesh's Mesh Control (9.3.2.1), and
//! its body, in the clear or after a CCMP header. [`super::payload`] reads what the body carries.

use skein_common::identity::MacAddress;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;

use super::ccmp::{CcmpHeader, NoCcmpHeader, Priority};

/// Frame control (9.2.4.1): the type and subtype in its first byte.
const TYPE_MASK: u8 = 0b0000_1100;
const MANAGEMENT: u8 = 0b0000_0000;
const DATA: u8 = 0b0000_1000;
const SUBTYPE_SHIFT: u8 = 4;
/// Frame control's second byte: To DS, From DS, Protected Frame, +HTC/Order.
const TO_DS: u8 = 1 << 0;
const FROM_DS: u8 = 1 << 1;
const PROTECTED: u8 = 1 << 6;
const ORDER: u8 = 1 << 7;
/// Management subtypes (Table 9-1).
const BEACON: u8 = 8;
const AUTHENTICATION: u8 = 11;
const ACTION: u8 = 13;
/// A data subtype with this bit carries no data: Null and `QoS` Null.
const NO_DATA: u8 = 0b0100;
/// A data subtype with this bit has `QoS` Control (Table 9-1).
const QOS: u8 = 0b1000;
/// Frame control and Duration/ID, before the first address (9.2.3).
const CONTROL: usize = 2;
const DURATION: usize = 2;
/// An address; the first is the receiver's (9.3.3.2), the second the transmitter's.
const ADDRESS: usize = 6;
/// Address 3 and Sequence Control, after the transmitter (9.3.2.1).
const ADDRESS_3_SEQUENCE: usize = 8;
/// `QoS` Control (9.2.4.5): A-MSDU Present (bit 7), Mesh Control Present (bit 8); and an HT Control
/// field after it in a `QoS` data frame with +HTC set.
const QOS_CONTROL: usize = 2;
const AMSDU_PRESENT: u8 = 1 << 7;
const MESH_CONTROL_PRESENT: u8 = 1 << 0;
const HT_CONTROL: usize = 4;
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
pub(crate) enum Kind<'p> {
    /// The frame's category.
    Known(Category),
    /// A data frame with data: its body tells its category ([`super::payload`]).
    Data(DataFrame<'p>),
    /// A data frame with data whose headers cannot be read: cut short, or protected without a
    /// CCMP header.
    Unreadable(NoDataHeader),
}

/// What a frame's header tells, and whether its receiver acknowledges it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Frame<'p> {
    /// Its category, or its data frame, whose body tells it.
    pub(crate) kind: Kind<'p>,
    /// Whether it is a management or data frame to one station: one its receiver acknowledges.
    pub(crate) acknowledged: bool,
}

/// A frame whose header is not all there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{0} bytes: no whole header")]
pub(crate) struct ShortFrame(pub(crate) usize);

/// Frame control (9.2.4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FrameControl {
    /// The protocol version, type and subtype.
    first: u8,
    /// To DS, From DS, More Fragments, …, Protected Frame, +HTC/Order.
    flags: u8,
}

impl FrameControl {
    /// The type's bits, in place.
    const fn frame_type(self) -> u8 {
        self.first & TYPE_MASK
    }

    /// The subtype (Table 9-1).
    const fn subtype(self) -> u8 {
        self.first >> SUBTYPE_SHIFT
    }

    /// Whether a data frame has Address 4: both DS bits set (9.3.2.1).
    const fn has_address_4(self) -> bool {
        self.flags & (TO_DS | FROM_DS) == TO_DS | FROM_DS
    }

    /// Whether the body is protected.
    const fn is_protected(self) -> bool {
        self.flags & PROTECTED != 0
    }

    /// Whether a `QoS` data frame has an HT Control field (+HTC).
    const fn has_ht_control(self) -> bool {
        self.flags & ORDER != 0
    }
}

/// What every frame's header starts with: frame control, Duration/ID and the receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Header {
    control: FrameControl,
    receiver: MacAddress,
}

impl Header {
    /// The header `prefix` starts with, and the bytes after the receiver; `None` for fewer bytes.
    fn parse(prefix: &[u8]) -> Option<(Self, &[u8])> {
        let (&[first, flags], rest) = prefix.split_first_chunk::<CONTROL>()?;
        let (_, rest) = rest.split_first_chunk::<DURATION>()?;
        let (&receiver, rest) = rest.split_first_chunk::<ADDRESS>()?;
        let header = Self {
            control: FrameControl { first, flags },
            receiver: MacAddress::new(receiver),
        };
        Some((header, rest))
    }
}

/// The frame whose first bytes are `prefix`.
///
/// # Errors
/// [`ShortFrame`] for fewer bytes than its header needs: the receiver, and an action frame's
/// category.
pub(crate) fn classify(prefix: &[u8]) -> Result<Frame<'_>, ShortFrame> {
    let short = ShortFrame(prefix.len());
    let (header, rest) = Header::parse(prefix).ok_or(short)?;
    let individual = !header.receiver.is_multicast();
    let subtype = header.control.subtype();
    let (kind, acknowledged) = match header.control.frame_type() {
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
        DATA => {
            let kind = match DataFrame::after(header, rest, prefix.len()) {
                Ok(frame) => Kind::Data(frame),
                Err(e) => Kind::Unreadable(e),
            };
            (kind, individual)
        }
        // Control and extension frames.
        _ => (Kind::Known(Category::Other), false),
    };
    Ok(Frame { kind, acknowledged })
}

/// A data frame with data, by its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// The data frame whose first bytes are `prefix`, as [`classify`] reads one.
    ///
    /// # Errors
    /// [`NoDataHeader`] for fewer bytes than its header takes, or a protected frame without its
    /// CCMP header.
    #[cfg(test)]
    pub(crate) fn parse(prefix: &'p [u8]) -> Result<Self, NoDataHeader> {
        let short = NoDataHeader::Short(prefix.len());
        let (header, rest) = Header::parse(prefix).ok_or(short)?;
        Self::after(header, rest, prefix.len())
    }

    /// The data frame of `header` whose bytes after the receiver are `rest`, of a frame whose
    /// first bytes are `length` long.
    fn after(header: Header, rest: &'p [u8], length: usize) -> Result<Self, NoDataHeader> {
        let short = NoDataHeader::Short(length);
        let control = header.control;
        let (&transmitter, rest) = rest.split_first_chunk::<ADDRESS>().ok_or(short)?;
        let (_, mut rest) = rest
            .split_first_chunk::<ADDRESS_3_SEQUENCE>()
            .ok_or(short)?;
        if control.has_address_4() {
            (_, rest) = rest.split_first_chunk::<ADDRESS>().ok_or(short)?;
        }
        let (priority, msdus, mesh) = if control.subtype() & QOS == 0 {
            (Priority::NONE, Msdus::One, Mesh::None)
        } else {
            let (&[first, second], after) = rest.split_first_chunk::<QOS_CONTROL>().ok_or(short)?;
            rest = after;
            if control.has_ht_control() {
                (_, rest) = rest.split_first_chunk::<HT_CONTROL>().ok_or(short)?;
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
        let body = if control.is_protected() {
            let (ccmp, ciphertext) = CcmpHeader::parse(rest)?;
            Body::Protected { ccmp, ciphertext }
        } else {
            Body::Clear(rest)
        };
        Ok(Self {
            receiver: header.receiver,
            transmitter: MacAddress::new(transmitter),
            priority,
            msdus,
            mesh,
            body,
        })
    }
}

#[cfg(test)]
mod tests;
