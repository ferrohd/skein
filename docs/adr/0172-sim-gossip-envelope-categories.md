# ADR-172 Airtime: gossip's envelope in categories of its own, `gossip`, `gossip-copy` and `gossip-flood`, all control

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-113 item 3 ("gossip counts as `gossip` in any envelope") and ADR-134 item 3 (the
  categories split by envelope); 08 §2.4, §2.6, §3 (T7, T11), §4
- **Issue / PR:** #418 (S2.26); #289 (ADR-171)

## Decision
Owner decisions on #418, taken while planning #289 (2026-12-30).
1. **Gossip is split by its batman-adv envelope,** as ADR-134 item 3 split `multicast`:
   - `gossip`: the gossip (UDP to 239.73.0.1:7373, 04 §9, §14) in batman-adv's multicast packet type;
   - `gossip-copy`: a unicast copy of a gossip packet, one to each of its destinations (`BATADV_UNICAST`, or
     `BATADV_UNICAST_4ADDR` with `BATADV_P_DATA`);
   - `gossip-flood`: each send of a batman-adv broadcast (`BATADV_BCAST`) carrying gossip.

   The record's plaintext tells them apart by batman-adv's packet type (`payload.rs`), as it does for `multicast`,
   `multicast-copy` and `flood`.
2. **`gossip` keeps its name,** narrowed to the multicast packet type, as `multicast` was by ADR-134. A run recorded
   before this ADR, judged again with `skein-sim assess`, reads its `airtime.csv` as written: its `gossip` rows hold
   the gossip in every envelope.
3. **All three count in the control share** (REQ-NET-06), as `gossip` did in any envelope. So `control_pct` is
   unchanged on the same records, and a gossip flood counts in control, not in the flood share. T7 judges `frames` of
   `gossip-flood` == 0, and T11's flood share holds the other floods.
4. **`sim-airtime` pins both new categories:**
   - 5 gossip datagrams of 1300 B, too long for the multicast packet type to one destination (1220 B, ADR-171), go as
     `gossip-copy`;
   - 5 short ones, sent while node 1's `multicast_forceflood` is set, go as `gossip-flood`: 3 sends of each on each
     band from node 1 and none from node 4, each one's airtime worked out by hand.
   - The test relies on `multicast_forceflood` replacing the node's own choice of envelope alone: it makes
     `batadv_mcast_forw_mode_check` return early for the node's own packets (`net/batman-adv/multicast.c:1111`,
     2026.4). batctl's man page and batman-adv's uapi kernel-doc (`batman_adv.h:442-447`) say it makes every node in
     the mesh flood; the code governs.

## Why
- **T7 could not judge gossip's envelope.** A flooded gossip packet's 3 sends counted as `gossip` in the control
  share, not as `flood`, and its unicast copies as `gossip`, not as `multicast-copy`. Yet T7 asks that Skein's gossip
  go only in the multicast packet type (ADR-171).
- **Gossip floods when the packet type is off mesh-wide** (ADR-171 item 4) while more than 16 nodes listen, or when a
  packet outgrows its limit. In a 50-node mesh, a flood costs 3 sends per node where the packet type costs one frame
  per tree edge (04 §12).
- **Exact and cheap:** the parser already tells the envelopes apart, and its cases for each were there. The change is
  two categories and one match arm becoming three.
- **Control, not flood:** gossip is control traffic whatever carries it (ADR-113), so REQ-NET-06's share stays what it
  measured; T7 looks at the category itself.

## Rejected alternatives
- **Only `gossip-flood`:** it covers the failure T7 names, but unicast copies would stay hidden, and the capability's
  switch-off produces them (#417).
- **No split, inferring the envelope from a per-originator capability metric** (`batctl meshif bat0
  mcast_flags_json`): useful on its own, but an inference, not what went on the air. It can follow later.
- **A new name for the packet type's gossip** (`gossip-multicast`): an old run's `gossip` would stay unambiguous, but
  the names would no longer pair with `multicast` and `multicast-copy`.
- **`gossip-flood` in the flood share:** it would change `control_pct` for every run with gossip floods.

## Consequences
- **Code:** `AirtimeCategory::{GossipCopy, GossipFlood}` (`skein-sim-model`, `records.rs`), both
  `AirtimeShare::Control`; `payload.rs`'s gossip arm is three.
- **Tests:**
  - the categories' text forms and shares;
  - the parser's flooded gossip (`gossip-flood`) and gossip copy (`gossip-copy`) cases;
  - the control sum of one second with every gossip envelope;
  - an assert of `frames` of `gossip-flood`;
  - `sim-airtime`'s gossip copies and floods, and its exact control sums with both;
  - planted bugs.
- **Docs:** 08 §2.4 (the airtime metrics), §2.6 (the categories, the control share), T7 and T11, §4's `sim-airtime`
  row; ADR-113 and ADR-134 are marked.
