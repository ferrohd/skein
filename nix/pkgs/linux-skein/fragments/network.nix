# SPDX-FileCopyrightText: 2026 Alessandro Ferrara
# SPDX-License-Identifier: GPL-2.0-only
# Network (07 §5.1): bridge br0 with IGMP/MLD snooping (04 §8), nftables bridge and inet tables
# incl. NAT for gateways (04 §7, §11), tc rate caps on bat0 egress (04 §7) and fq_codel (04 §3).
{ lib, ... }:
let
  inherit (lib.kernel) yes module;
in
{
  BRIDGE = module;
  BRIDGE_IGMP_SNOOPING = yes;
  IPV6 = yes;
  NF_TABLES = module;
  NF_TABLES_BRIDGE = module;
  NF_TABLES_INET = yes;
  NF_CONNTRACK = module;
  # `ct state established,related` (04 §11).
  NFT_CT = module;
  # `limit rate over 10/second` for mDNS from EUDs (04 §7).
  NFT_LIMIT = module;
  # `socket cgroupv2` for local bulk daemons → CS1 (04 §7).
  NFT_SOCKET = module;
  # Gateway NAT: `masquerade` on the WAN port (04 §11).
  NFT_NAT = module;
  NFT_MASQ = module;
  # `tc qdisc add dev bat0 clsact` + flower + police (04 §7).
  NET_SCH_INGRESS = module;
  NET_CLS_ACT = yes;
  NET_CLS_FLOWER = module;
  NET_ACT_POLICE = module;
  NET_SCH_FQ_CODEL = module;
}
