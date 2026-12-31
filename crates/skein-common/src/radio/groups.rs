// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The multicast groups and ports of 04 §9 that the simulator sends to today, and gossipd, pttd and
//! cotd will (ADR-178 item 4): the gossip's, ATAK's SA and `GeoChat`, and the talkgroups' RTP. 04
//! §9's unicast plan, the mesh subnet and the nodes' and the service's addresses, is `identity`'s.

use std::net::{Ipv4Addr, SocketAddrV4};

/// The gossip's group (04 §9, §14).
pub const GOSSIP_GROUP: Ipv4Addr = Ipv4Addr::new(239, 73, 0, 1);
/// The gossip's UDP port (04 §9, §14).
pub const GOSSIP_PORT: u16 = 7373;

/// ATAK's SA group and port (04 §9).
pub const SA_GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 2, 3, 1), 6969);
/// ATAK's `GeoChat` group and port (04 §9).
pub const CHAT_GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 10, 10, 1), 17012);
/// The talkgroups' RTP groups, `239.73.16.n` (04 §9), less the talkgroup's number.
pub const TALKGROUP_NETWORK: [u8; 3] = [239, 73, 16];
/// The first port of the talkgroups' RTP, talkgroup n's at this plus 2n (04 §9).
pub const TALKGROUP_BASE_PORT: u16 = 40_000;
