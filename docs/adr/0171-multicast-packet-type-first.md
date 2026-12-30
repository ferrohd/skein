# ADR-171 Multicast: batman-adv's multicast packet type for every packet that fits, unicast copies only for larger ones **[Amended by S2.25 (#639): #417 pins the limit at two destinations, 1212 B, not the 932 B at 49]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-042 and ADR-057 (the order of batman-adv's envelopes, the size limit); 01
  REQ-NET-04; 03 §6.1, §6.2; 04 §1, §2.1, principle 5, §5, §8, §12; 07 (video); 08 T7; 10 N4
- **Issue / PR:** #289; follow-ups #50 (S3.07), #104 (S9.03), #418 (S2.26), #629

## Decision
Owner decisions on #289 (option 1 of its decision proposal).
1. **Skein uses batman-adv 2026.4's order as it is.** Per packet, `batadv_mcast_forw_mode_by_count` picks:
   - the **multicast packet type** whenever every originator announces the capability and the frame with its
     destination list fits 1280 B, however few the subscriber nodes: one 802.11 unicast frame (ACK, retries, unicast
     rate) per distinct next hop, carrying the destinations behind it;
   - else **unicast copies**, one per subscriber node from the source, up to `multicast_fanout` (16);
   - else a **flood** (3 sends per node).
   - Always flooded: broadcasts, IGMP/MLD reports, link-local groups (224.0.0.0/24, ff02::1, which every bridged node
     asks for), and non-IP or VLAN-tagged multicast.
2. **The size limit is exact:** the inner Ethernet frame + 12 B + 6 B per destination (+ 2 B for an even count)
   ≤ 1280 B (`IPV6_MIN_MTU`). UDP over IPv4 then carries up to 1220 B to 1 destination, 1128 B to 16 and 932 B to 49.
   Skein's own packets are sized to fit:
   - voice ≈ 150 B;
   - CoT and gossip ≤ 900 B (1248 B with 49 destinations);
   - video 752 B (4 × 188 B), up to 79 subscriber nodes.
3. **No second batman-adv patch:** neither unicast copies first (option 2) nor one copy for a single destination
   (option 3). The access category at relays, which the multicast packet type loses, is #435's fix (S3.13b), needed
   anyway for groups above 16 destinations.
4. **The capability is mesh-wide, so radiod guards it.**
   - One node with an active hard interface below 1280 B, or whose OGMs carry no multicast announcement, turns the
     packet type off for every sender: for as long as it is in the mesh, and for up to 400 s after it leaves, until
     its originator entry is purged (2 × `BATADV_PURGE_TIMEOUT`).
   - `skein-radiod` refuses to add an interface below `IPV6_MIN_MTU` (`include/uapi/linux/ipv6.h`) to `bat0`, a
     decision outcome with a reason (amendment to #50, S3.07). In v1 it never fires: the hard interfaces are 1560 B
     (04 §4.1, §4.3).
5. **A knob upstream** (a minimum destination count for the packet type, or a features bitset) is a deferred issue,
   #629, not v1.
6. **T7 judges the envelope per traffic class** with the airtime categories: `multicast`, `multicast-copy` and
   `flood` frames per node (ADR-134). Gossip gets categories of its own with #418 (S2.26, ADR-172).

## Findings
batman-adv 2026.4 as Skein pins it, with no local patches (`net/batman-adv/`), re-verified on 2026-12-30; upstream
master `154c10175ec5` (2026-12-04) changes none of it.
- **Order:** `multicast.c:1202-1220`. The packet type needs `!num_no_mc_ptype_capa`, the node's own flag,
  `skb->len + hdrlen(count) <= IPV6_MIN_MTU`, and `batadv_mcast_forw_push()` succeeding, which fails only on memory or
  headroom (`multicast_forw.c:1111-1165`). Unicast copies come only after it, if `count <= multicast_fanout` (:1216).
- **No knob:** `multicast_mode` (netlink `multicast_forceflood`) stops only the node's own optimisation (:1111), and a
  node with it set still announces the capability and relays the packet type. `multicast_fanout` is read only at
  :1216. No module parameter, sysfs entry or netlink attribute selects the packet type.
- **The capability:**
  - a node sets its flag only while every active hard interface is ≥ 1280 B, checked every 500 ms (:246-264);
  - originators without it, or without a multicast TVLV, are counted (:1835-1849, :1864-1870);
  - a new originator starts with the flag (`originator.c:985-987`);
  - the count drops when the originator entry is released, after 2 × `BATADV_PURGE_TIMEOUT` (400 s) without an
    accepted OGM (`originator.c:1217-1218`, `multicast.c:2202`).
- **Header** (`batadv_mcast_forw_packet_hdrlen`, `multicast_forw.c:1064-1076`): 6 B (`struct batadv_mcast_packet`) +
  4 B (TVLV header) + 2 B (tracker) + 6 B per destination, + 2 B for an even count. The check runs before the push,
  on the inner Ethernet frame (`multicast.c:1212`).
  - So 04's "≈ 986 B at 50 nodes" (1280 − 6 × 49) overstated the limit by 54 B. EUD packets of 933–986 B flood where
    the plan said they don't.
  - The upstream wiki's example limits (`Multicast-Packet-Type.rst:190-197`) are 32–44 B below what the code allows;
    the code governs.
- **Measured in the simulator** (ADR-113, ADR-134, `sim-airtime`): datagrams to a single subscriber node went as the
  multicast packet type, and 1300-B ones as unicast copies.
- **At relays:**
  - Priority: `batadv_recv_mcast_packet` and `batadv_mcast_forw_packet` do not re-derive the skb priority from the
    inner DSCP, as unicast and broadcast relays do (`routing.c:789`, :1341). mac80211 then sends the relay's copy in
    AC_BE (#435, open-mesh #467).
  - Next hop: a relay of the packet type asks the default originator table (`multicast_forw.c:980`). That table skips
    the node hop penalty and the same-interface halving (`bat_v_ogm.c:500-502`), where a unicast relay uses the table
    of the interface it received on (`routing.c:792`). So a multicast relay may forward on the band it received on
    (inference; not measured).
- **Upstream intent:** commit `90039133221e` (2023): the packet type is used if every check passes, "otherwise we fall
  back to one or more batman-adv unicast packet transmissions, if possible. Or if not possible we will fall back to
  classic flooding". The upstream wiki (`Multicast-optimizations.rst`) describes the same order.

## Why
- **Never more transmissions than unicast copies,** and fewer whenever destinations share a path: from the end of a
  6-node chain, 5 frames against 1 + 2 + 3 + 4 + 5 = 15. Both envelopes are ACKed 802.11 unicast at the unicast rate.
- **The only path without flooding above 16 destinations:** SA and gossip reach every node, so from 18 nodes on, every
  packet of theirs too large for the packet type floods.
- **Its weak points sit in a path Skein needs anyway.** The lost access category and the band choice at relays are in
  the packet type's forwarding path, which carries every group of more than 16 destinations whatever the order. So
  they are fixed there (#435), not avoided by reordering.
- **No patch to carry:** upstream chose this order on purpose, and a local reordering would be a second batman-adv
  patch (`risk:high`, GPL-2.0-only) through every bump (N17).

## Rejected alternatives
- **Unicast copies first** (a local patch testing `count <= multicast_fanout` before the packet type): per-hop
  priority and per-interface routing at relays up to 16 destinations without #435. But a second patch, more airtime
  wherever paths share hops (04 §12 counts gossip "once per tree edge"), and #435 is still needed above 16.
- **One unicast copy for a single destination:** no airtime cost and 8 B less, but still a patch, for a small gain
  once #435 lands. Revisit only if a measurement shows the relay's band choice hurts.
- **Keeping "unicast copies first" as the intent:** no setting gives it (Findings), so the plan would describe
  behaviour Skein never has.

## Consequences
- **Plan text:** 01 REQ-NET-04; 03 §6.1 step 3 and §6.2 step 3; 04 §1 (Multicast row), §2.1 (two rows), principle 5,
  §5 (`multicast_fanout` and the packet type's requirements), §8 (the order, the size, the delivery table,
  verification), §12 (gossip's header); 07 (video groups); 08 T7 and the `sim-airtime` row; 10 N4. ADR-042 and
  ADR-057 are marked in 02.
- **Out of scope:** the claims that batman preserves the access category at every hop (ADR-041, 04 §2.1, §10, 01
  REQ-NET-05, 03 §6.1's "AC_VO at every hop") stay for #435 (S3.13b) and #436 (S3.13c).
- **Issues amended:**
  - **#50 (S3.07):** radiod refuses an interface below `IPV6_MIN_MTU`, which `nix/tests/header-numbers.nix` must
    list (`include/uapi/linux/ipv6.h`); a VM check that every originator announces `have_mc_ptype_capa`.
  - **#104 (S9.03):** T7 judges the envelope per traffic class.
  - **#417 (S2.25)** tests the packet type across a relay, the 932-B limit and the capability's switch-off under this
    ADR. **[S2.25 (#639): the limit to the byte at its two destinations, a 1212-B UDP payload in the packet type and a
    1213-B one as copies; the 932 B is 04 §8's limit at 49 destinations (T7, S9.03)]**
  - **#418 (S2.26)** gives gossip categories of its own (ADR-172).
- **Risks:** N4's mitigation names the mesh-wide capability. A batman node outside Skein's release that sends no
  multicast TVLV turns the packet type off as well, and 802.1Q-tagged multicast always floods.
