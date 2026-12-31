// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What only the tests use of this module's types: no binary compiles it.

use super::TrafficProblem;

impl TrafficProblem {
    /// Stable, low-cardinality label, which the tests compare; no log reads it yet.
    #[must_use]
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::NotANode(_) => "not-a-node",
            Self::NoNodes(_) => "no-nodes-listed",
            Self::Repeated { .. } => "node-repeated",
            Self::ToItself { .. } => "flow-to-itself",
            Self::BurstNotShorter => "burst-not-shorter",
            Self::NoEud { .. } => "no-eud",
            Self::NoGateway(_) => "no-gateway",
            Self::NotAVideoSource(_) => "not-a-video-source",
            Self::SecondVideoSource(_) => "second-video-source",
            Self::StartsAfterTheEnd(_) => "flow-starts-after-the-end",
            Self::NameTaken(_) => "flow-name-taken",
            Self::UdpWithoutRate => "udp-without-rate",
            Self::UdpWithoutSize => "udp-without-size",
            Self::SizeWithTcp => "size-with-tcp",
        }
    }
}
