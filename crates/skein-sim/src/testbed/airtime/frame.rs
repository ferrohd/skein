// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a frame is (ADR-112), from its 802.11 header (9.2.4), which stays in the clear: CCMP
//! encrypts a data frame's body alone (12.5.3), so a data frame is told only by its receiver, a
//! group or one station. Telling batman-adv's packets apart in the body is S2.12b's.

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
pub enum Category {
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
    /// A data frame to a group: batman-adv's broadcasts (S2.12b tells them apart).
    #[strum(to_string = "group-data")]
    GroupData,
    /// A data frame to one station: batman-adv's unicast packets and ELP probes.
    #[strum(to_string = "unicast-data")]
    UnicastData,
    /// A control frame, or a data frame without data.
    #[strum(to_string = "other")]
    Other,
}

impl TextForm for Category {
    const WHAT: &'static str = "airtime category";
}

/// A frame's category, and whether its receiver acknowledges it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame {
    /// What its airtime counts as.
    pub category: Category,
    /// Whether it is a management or data frame to one station: one its receiver acknowledges.
    pub acknowledged: bool,
}

/// A frame whose header is not all there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("{0} bytes: no whole header")]
pub struct ShortFrame(pub usize);

/// The frame whose first bytes are `prefix`.
///
/// # Errors
/// [`ShortFrame`] for fewer bytes than its header needs: the receiver, and an action frame's
/// category.
pub fn classify(prefix: &[u8]) -> Result<Frame, ShortFrame> {
    let short = ShortFrame(prefix.len());
    let control = *prefix.first().ok_or(short)?;
    let receiver = prefix.get(RECEIVER).ok_or(short)?;
    let individual = receiver.first().is_some_and(|first| first & GROUP == 0);
    let subtype = control >> SUBTYPE_SHIFT;
    let (category, acknowledged) = match control & TYPE_MASK {
        MANAGEMENT => {
            let category = match subtype {
                BEACON => Category::Beacon,
                AUTHENTICATION => Category::Peering,
                ACTION if *prefix.get(ACTION_CATEGORY).ok_or(short)? == SELF_PROTECTED => {
                    Category::Peering
                }
                _ => Category::Management,
            };
            (category, individual)
        }
        DATA if subtype & NO_DATA != 0 => (Category::Other, individual),
        DATA if individual => (Category::UnicastData, true),
        DATA => (Category::GroupData, false),
        // Control and extension frames.
        _ => (Category::Other, false),
    };
    Ok(Frame {
        category,
        acknowledged,
    })
}

#[cfg(test)]
mod tests;
