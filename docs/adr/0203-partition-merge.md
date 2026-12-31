# ADR-203 partition-merge: a barbell split past the originator purge, the merge measured in RFC 6412's terms

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** 08 §2.5 (`partition-merge`); 12 §5 (S2.14e)
- **Issue / PR:** #763 (S2.14e)

## Decision
Owner decisions on #763, 2026-12-31.
1. **The barbell:** relays 1 and 2, fixed `[[nodes]]` 71 m apart, `chain-k`'s spacing (ADR-195: the closest whole
   metre with no skip link); two bells, the groups `west` and `east`, which split the rest of `--nodes` (2 and 1 at 5
   nodes), each member at random in a 65-m square whose near side is 71 m behind its relay; no shadowing.
   - Every member is 142 m or more from the far relay: −80 dBm on `mesh24`, the threshold, where mac80211 makes no
     peer (ADR-187), and beyond `mesh5`'s 99 m.
   - **65 m** is the largest side, in 5-m steps, whose far corners stay in range of their relay on `mesh24` (139.8 m;
     70 m puts them at 145 m). Its diagonal, 92 m, is in range on both bands, so each bell is a full mesh on both, as
     a barbell's bells are (two complete graphs joined by a path), wherever the seed puts its members.
   - `checks.sim-scenarios` pins, at 5, 20 and 50 nodes: the bar's link in range and the only link between the sides
     on each band; each side a relay and the whole of one group; each bell a full mesh on each band, with its relay in
     range of every member on `mesh24`; the sides apart in the split; and the split longer than 401 s.
2. **One split, 420 s:** the bar's link cut on both bands at 150 s, restored at 570 s; the run ends at 660 s.
   - **420 s** is the first 30-s step past 401 s: batman-adv frees an originator it has not heard for 2 ×
     `BATADV_PURGE_TIMEOUT` (400 s), in a purge every 1 s. Before that the merge would find what it left (Findings);
     after it, the merge peers again and finds its neighbour, the far originators and their clients anew.
   - **150 s:** 60 s of flows first, as in `node-churn` (ADR-201).
   - **660 s:** 90 s after the merge, as `node-churn` leaves after each failure: the merge's expected 5–7 s, its full
     convergence held for 5 s, and the throughput average's 8.5 s to 90 % (Findings), with room.
3. **Two probes, one each way** (50 datagrams a second, ADR-187), from one bell's `first` member's EUD to the other's
   `last`: each side asks the far originators for their clients on its own, so the merge can differ by direction.
4. **Asserted: no loops** (04 §6). **Measured only** (ADR-187 item 4), in `sim-library`'s summary, from the instants
   of the `link_cut` and the `link_restore`, in RFC 6412's terms:
   - the sides, as batman-adv's neighbours made them before the split, and each looped second;
   - the split: when each node's routes to the far side left its dumps, and each probe's last datagram before it;
   - the merge's **restoration** (RFC 6414 §3.3.5): when the bar's station was established again on each band, and
     batman-adv's neighbour back, at each relay;
   - **First Route Convergence** (§3.6.2): each probe's first datagram after the merge, and when its sender's table
     first held a route to the receiver;
   - **Full Convergence** (§3.6.1): when every node's table held every other node, held for 5 s (§3.7.5's
     Sustained Convergence Validation Time, its minimum), by the route dumps (RFC 6413 §5.9), so within their 1-s
     period; and each node's first full table;
   - each probe's **Route Loss of Connectivity Period** (§3.6.5): the datagrams it lost from the merge on, over its
     50 a second, leaving out the last 2 s (§3.7.6's Forwarding Delay Threshold); and its duplicates and reordering
     (impaired packets, §3.8.1).
5. **No CoT, no DHCP, no gossip:** T16's SA picture is gossip's (S4.05), T4's DHCP S3.14's.

## Findings
- **The first run** (5 nodes, `sim-library`, 2026-12-31, alone on the host; stock batman-adv, ELP every 500 ms, OGM
  every 1 s): no loops; the dumps' 1-s period bounds each time below.
  - **The split:** wpa_supplicant removed the bar's stations 35–47 s after the cut; batman-adv kept the neighbour
    200 s, and every node's routes to the far side left 200–201 s after the cut.
  - **The merge:** the bar peered again on both bands, and batman-adv had its neighbour, by the first dump (+1 s);
    every far route was back at +1–2 s, and every table was full from +2 s on (full convergence). Each probe's first
    datagram came at +4.18 s (west to east) and +4.20 s (east to west), 2.2 s after its sender's first route, and none
    was lost after it: a loss of connectivity of 4.18 and 4.20 s, no duplicates, no reordering. The 2.2 s fits the
    client table's second request (3 s after a first one dropped, above) and the EUD's ARP retries (1 s apart); the run
    cannot tell them apart.
  - **The new link's throughput** started at 9.9 Mb/s on both bands, batman-adv's average reaching 38 Mb/s about 10 s
    later.
- **batman-adv in the split** (the pinned 2026.4; `originator.c`, `routing.c`, `bat_v.c`):
  - 200 s after a far originator's last OGM its neighbour entries are purged (`BATADV_PURGE_TIMEOUT`); with no
    router left, `batadv_update_route` deletes the route and the originator's global clients
    (`batadv_tt_global_del_orig`), and the originator dump skips it. So the dumps lose the far side at about 200 s.
  - At 400 s the originator itself is freed (`2 * BATADV_PURGE_TIMEOUT`, `batadv_purge_orig_node`), with its
    sequence-number windows; the dumps cannot show it. DAT entries expire at 300 s; bridge loop avoidance's claims are
    learned on a node's own LAN, not across the mesh.
  - Until 200 s, unicast to the far side goes to the stale next hop and is lost; after it, the source drops it, as it
    knows no originator for the client.
- **batman-adv at the merge:** a new originator's reset protection has already expired, so its first numbers are
  taken. Its clients come in a full table, asked for with a TT_REQUEST when its first OGM carries a table version.
  That request is likely sent before the new route is installed (TVLVs are processed before the route update in
  `batadv_v_ogm_process_per_outif`), so it is dropped, and a new one waits `BATADV_TT_REQUEST_TIMEOUT` (3 s): the
  clients about 3–4 s after the first OGM (not observed; the probes' first datagram against the sender's first route
  shows it). An OGM is dropped until ELP came from its neighbour, and a new neighbour's throughput is 0 until the
  node's next ELP tick; the average then takes 1/8 of each sample, about 8.5 s to 90 % of a step.
- **802.11s** (wpa_supplicant 2.12.2, `user_mpm`): the kernel's inactivity timer is off (`plink_timeout` 0);
  wpa_supplicant removes an idle peer after `mesh_max_inactivity` (30 s, 04 §4.1), up to 19 s of jitter and 4 s of
  disassociation: at 34–53 s. When the link is back, a beacon makes a peer candidate, and the cached PMKSA (12 h) skips
  SAE: AMPE alone. Three failed authentications block a peer until its entry is freed; an abrupt restore does not
  risk it, a link that comes back by degrees might (S2.14c's gray zone).
- **The format:** grid placement grows east and north alone, so a grid bell west of the bar would grow towards it at
  larger sizes; random placement keeps each bell in its square at every size. A link event without `band` acts on
  both bands of two `ground` nodes; a cut sets the link 10 dB below wmediumd's edge.
- **RFC 6412/6413/6414:** the cut is not a convergence event in RFC 6412's sense (no next-best path: the flow stops);
  the merge is a reversion without instant loss, its instant the tester's (RFC 6413 §4.1); route dumps are an allowed
  observation within their period (§5.9); a convergence must hold for the validation time, at least 5 s (RFC 6412
  §3.7.5); RFC 6414 parts the link's restoration from the traffic's reversion.
- **State of the art:** no published measurement of a merge after a split longer than an originator purge was
  found. A relay reset took BATMAN 15–61 s to reroute (Abolhasan, Hagelstein and Wang, APCC 2009, 10 runs); after a
  whole mesh rebooted, batman-adv forwarded its first ping 23 s later (Battle of the Mesh v8, one run); Battle of the
  Mesh V5 turned a gateway off for 2 minutes and measured its return, 3 runs per protocol. A barbell is the extremal
  case for a random walk across a bottleneck (Aldous and Fill), so for T16's gossip later.

## Why
- **One bar link:** one cut separates the bells at every size; the format names it with two node IDs.
- **Full-mesh bells:** the merge's times are the bar's, not the bells' depth.
- **Past the purge:** a shorter split never tests the merge from scratch; the plan's row asks for it.
- **RFC 6412's terms:** the measurements compare with the methodology others use, and say what a 1-s dump can tell.

## Rejected alternatives
- **Bells as ladders at `typical`'s spacing** (90-m grids of 2 columns): 12 rows at 50 nodes, about 11 hops, so a
  bell's depth would add to the merge.
- **One relay:** it would reach several far members, so the split would need a cut for each, naming members that exist
  at some sizes only.
- **Shorter splits besides** (120 s: the stale routes kept; 300 s: the originators kept): outside the issue's scope,
  4 to 11 minutes more; a task that needs them adds them.
- **Moving the bells apart** (group mobility, #241): gradual, through gray zones, with no clean instant.
- **One probe:** each direction asks for the other's clients on its own.
- **CoT from every EUD:** its return is set mostly by its own 30-s period; T16 is gossip's.

## Consequences
- **Files:** `sim/scenarios/partition-merge.toml`; `nix/tests/sim-scenarios.py` (`barbell`, `split_past_purge`; the
  node rows' group); `nix/tests/vm/sim-library.py` (`merge`, and `tables` shared with node-churn's).
- **Plan text:** 08 §2.5 (`partition-merge`); 12 §5 (S2.14e).
- **Costs:** `sim-library` runs about 13 minutes longer at 5 nodes.
- **Risks:** stock batman-adv could loop for a moment at a merge, which would fail `no-loops`; the first run had none
  (at 5 nodes; the nightly's 20 say more).
