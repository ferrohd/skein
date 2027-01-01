// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What makes the core observe and plan again (ADR-183): its start, a change of the desired state,
//! a kernel or `wpa_supplicant` event, a lost event, and every 60 s. Its own actions make it
//! verify ([`Input::Ran`](crate::Input::Ran), ADR-175 item 4). Events are wake-ups, not data: the
//! planner always compares the whole desired and observed state.

use std::time::Duration;

use skein_common::error::is_kind;
use skein_common::name::{TextForm, UnknownName};
use strum::{Display, EnumDiscriminants, EnumString, IntoStaticStr, VariantArray};

/// How long after a full observe the core asks for the next, its periodic deadline (ADR-183 item
/// 4): T27's radio recovery limit (07 §8.1 "radio ≤ 60 s", 08 §4 T27), so drift that announces
/// nothing, such as a TX power an outside tool changed, is corrected within the time a radio
/// recovery may take.
pub const PERIODIC_OBSERVE: Duration = Duration::from_secs(60);

/// A source of kernel and `wpa_supplicant` events that wakes the core (ADR-183 item 2). The
/// shell's reader of each coalesces a burst into one wake-up. The text form is its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventSource {
    /// rtnetlink's link and address events.
    #[strum(to_string = "rtnetlink")]
    Rtnetlink,
    /// nl80211's radar and CAC events.
    #[strum(to_string = "nl80211")]
    Nl80211,
    /// batman-adv's events.
    #[strum(to_string = "batman-adv")]
    BatmanAdv,
    /// A `wpa_supplicant`'s control-socket events.
    #[strum(to_string = "wpa-supplicant")]
    WpaSupplicant,
}

impl TextForm for EventSource {
    const WHAT: &'static str = "event source";
}

const _: () = is_kind::<EventSource>();

/// How events were lost, so that only a full observe restores the view (ADR-183 item 3). The text
/// form is its label.
#[derive(Display, EnumString, IntoStaticStr, VariantArray)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Loss {
    /// A netlink socket overran (`ENOBUFS`, netlink(7)); `NETLINK_NO_ENOBUFS` is never set
    /// (ADR-129).
    #[strum(to_string = "netlink-overrun")]
    NetlinkOverrun,
    /// A netlink connection ended (ADR-168).
    #[strum(to_string = "netlink-closed")]
    NetlinkClosed,
    /// A `wpa_supplicant`'s control socket was lost, or it sent `CTRL-EVENT-TERMINATING`.
    #[strum(to_string = "wpa-supplicant-lost")]
    WpaSupplicantLost,
    /// The Wi-Fi driver was reloaded (07 §8.1).
    #[strum(to_string = "driver-reload")]
    DriverReload,
}

impl TextForm for Loss {
    const WHAT: &'static str = "event loss";
}

const _: () = is_kind::<Loss>();

/// How much an observe reads (ADR-183).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Everything: the netlink dumps and each `wpa_supplicant`'s state (items 1, 3 and 4).
    Full,
    /// Again what the wake-up concerns, coalesced by the reader that woke the core (item 2).
    Again,
}

/// What makes the core observe (ADR-183), and so its reason to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, EnumDiscriminants)]
#[strum_discriminants(
    name(WakeKind),
    derive(Display, EnumString, IntoStaticStr, VariantArray, Hash),
    strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>),
    doc = "The kind of a [`Wake`]. The text form is its label."
)]
pub enum Wake {
    /// radiod started, after subscribing to its event sources, so an event during the first
    /// observe is not lost (item 1).
    #[strum_discriminants(strum(to_string = "start"))]
    Start,
    /// The desired state changed: the configuration was read again after `/apply` (item 2,
    /// ADR-182).
    #[strum_discriminants(strum(to_string = "desired-changed"))]
    DesiredChanged,
    /// A kernel or `wpa_supplicant` event (item 2).
    #[strum_discriminants(strum(to_string = "event"))]
    Event(EventSource),
    /// Events were lost (item 3).
    #[strum_discriminants(strum(to_string = "lost"))]
    Lost(Loss),
    /// [`PERIODIC_OBSERVE`] passed since the last full observe (item 4).
    #[strum_discriminants(strum(to_string = "periodic"))]
    Periodic,
}

impl TextForm for WakeKind {
    const WHAT: &'static str = "wake-up";
}

const _: () = is_kind::<WakeKind>();

impl Wake {
    /// Its kind, whose text form is its label.
    #[must_use]
    pub fn kind(self) -> WakeKind {
        self.into()
    }

    /// How much the observe it asks for reads.
    #[must_use]
    pub const fn scope(self) -> Scope {
        match self {
            Self::Start | Self::Lost(_) | Self::Periodic => Scope::Full,
            Self::DesiredChanged | Self::Event(_) => Scope::Again,
        }
    }
}
