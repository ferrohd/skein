// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The multicast groups and ports of 04 §9 that the simulator sends to today, and gossipd, pttd and
//! cotd will (ADR-178 item 4): the gossip's, ATAK's SA and `GeoChat`, and the talkgroups' RTP and
//! RTCP. 04 §9's unicast plan, the mesh subnet and the nodes' and the service's addresses, is
//! `identity`'s.

use std::fmt;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::num::NonZeroU8;
use std::ops::RangeInclusive;

use serde::Deserialize;
use thiserror::Error;

use super::nonzero_in;

/// The gossip's group (04 §9, §14).
pub const GOSSIP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 73, 0, 1);
/// The gossip's UDP port (04 §9, §14).
pub const GOSSIP_PORT: u16 = 7373;

/// ATAK's SA group and port (04 §9).
pub const SA_GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 2, 3, 1), 6969);
/// ATAK's `GeoChat` group and port (04 §9).
pub const CHAT_GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 10, 10, 1), 17012);
/// The talkgroups' RTP groups, `239.73.16.n` (04 §9), less the talkgroup's number.
const TALKGROUP_NETWORK: [u8; 3] = [239, 73, 16];
/// The first port of the talkgroups' RTP, talkgroup n's at this plus 2n (04 §9).
const TALKGROUP_BASE_PORT: u16 = 40_000;

/// A PTT talkgroup, 1–16 (04 §9): its RTP and RTCP are [`talkgroup_rtp`] and [`talkgroup_rtcp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "i64")]
pub struct Talkgroup(NonZeroU8);

impl Talkgroup {
    /// The talkgroups, 1–16: talkgroup n is RTP 239.73.16.n (04 §9), and there are 16 (04 §9,
    /// 07 §7.1).
    pub(crate) const RANGE: RangeInclusive<u8> = 1..=16;

    /// The value `n`, if it is in range.
    #[must_use]
    pub const fn new(n: u8) -> Option<Self> {
        match nonzero_in(n, &Self::RANGE) {
            Some(talkgroup) => Some(Self(talkgroup)),
            None => None,
        }
    }

    /// The talkgroup's number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0.get()
    }
}

impl TryFrom<i64> for Talkgroup {
    type Error = TalkgroupError;

    fn try_from(value: i64) -> Result<Self, Self::Error> {
        u8::try_from(value)
            .ok()
            .and_then(Self::new)
            .ok_or(TalkgroupError(value))
    }
}

impl fmt::Display for Talkgroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TG{}", self.0)
    }
}

/// A talkgroup outside 1–16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error(
    "a talkgroup is {min}–{max}, got {0}",
    min = Talkgroup::RANGE.start(),
    max = Talkgroup::RANGE.end()
)]
pub struct TalkgroupError(i64);

/// Talkgroup n's RTP group and port: `239.73.16.n`, port 40000 + 2n (04 §9).
#[must_use]
pub const fn talkgroup_rtp(talkgroup: Talkgroup) -> SocketAddrV4 {
    let [a, b, c] = TALKGROUP_NETWORK;
    let n = talkgroup.get();
    SocketAddrV4::new(
        Ipv4Addr::new(a, b, c, n),
        TALKGROUP_BASE_PORT.saturating_add(widen(n).saturating_mul(2)),
    )
}

/// Talkgroup n's RTCP group and port: its RTP's group, the port after its RTP's (04 §9).
#[must_use]
pub const fn talkgroup_rtcp(talkgroup: Talkgroup) -> SocketAddrV4 {
    let rtp = talkgroup_rtp(talkgroup);
    SocketAddrV4::new(*rtp.ip(), rtp.port().saturating_add(1))
}

/// `n` as a port's width: `u16::from` is not callable in a `const fn`.
const fn widen(n: u8) -> u16 {
    u16::from_be_bytes([0, n])
}

#[cfg(test)]
mod tests;
