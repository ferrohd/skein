// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! skein-sim's netlink code, sealed for its move into the crate `skein-netlink` (ADR-178): the
//! generic netlink codec with nl80211's `card_max` ([`genl`]), batman-adv's dumps ([`batman`]),
//! nl80211's interfaces and stations ([`nl80211`]), the rates the kernel measures ([`rate`]), the
//! [`Connection`] of each socket and the [`NetlinkError`] of them all.
//!
//! Its modules (`testbed::genl`, `testbed::batman`, `testbed::rate`, `testbed::metrics::nl80211`
//! and this one's) import std, external crates, skein-common, skein-sim-model's `PeerLink` (until
//! skein-common's `radio` module holds it) and each other, nothing else of skein-sim. The rest of
//! skein-sim imports them only through the exports here, one by one, a module of exports per
//! module of the set, as the crate will export them.

mod connection;
mod error;
mod ifindex;
#[cfg(test)]
mod testing;

pub use self::connection::NetlinkSocket;
pub(crate) use self::connection::{Connection, Opened};
pub use self::error::NetlinkError;
pub(crate) use self::error::{GONE, errno, nl80211_refused, refused};
pub(crate) use self::ifindex::IfIndex;
#[cfg(test)]
pub(crate) use self::testing::{if_index, logged, logged_from};
pub use crate::testbed::genl::NoChannelMax;

/// The generic netlink codec, and nl80211's family, its `card_max` and its move of a wiphy.
pub(crate) mod genl {
    pub(crate) use crate::testbed::genl::{
        Dump, Family, Message, Wiphy, acknowledged, dump, flag, set_wiphy_netns, text_attr,
        u32_attr, wiphy_dump,
    };
    #[cfg(test)]
    pub(crate) use crate::testbed::genl::{emitted, header, recorded_bytes};
}

/// batman-adv's dumps of a mesh interface's originators, neighbours and local clients.
pub(crate) mod batman {
    pub(crate) use crate::testbed::batman::{
        Batadv, BatmanError, INACTIVE, LocalTranslations, Neighbour, Neighbours, Originators, Route,
    };
}

/// nl80211's mesh interfaces and their stations.
pub(crate) mod nl80211 {
    #[cfg(test)]
    pub(crate) use crate::testbed::metrics::nl80211::{Channel, Plink};
    pub(crate) use crate::testbed::metrics::nl80211::{
        Interface, Signal, Station, StationError, Width, interface_dump, station_dump,
    };
}

/// The rates the kernel measures, in its units.
pub(crate) mod rate {
    pub(crate) use crate::testbed::rate::{Bitrate, Throughput};
}
