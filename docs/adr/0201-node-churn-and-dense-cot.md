# ADR-201 node-churn: drawn members restart on a written schedule, one at a time; dense carries T7's CoT

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-187 (item 4: node-churn measures loops instead of asserting none; its finding on
  a restarted node's broadcasts; the library gains `node-churn` and `dense`'s load); 08 §2.5; 12 §5 (S2.14d)
- **Issue / PR:** #762 (S2.14d)

## Decision
Owner decisions on #762, 2026-12-31.
1. **`node-churn`'s field is `typical`'s grid** (90 m, seed 2), every member with an EUD, in a group named `field`.
   One node down leaves one mesh: the grid has no articulation point on `mesh24` at 5, 20 and 50 nodes (seeds 1, 5
   and 6 have one, at 5 or 50 nodes). `checks.sim-scenarios` pins it, with the schedule's one node down at a time.
2. **Roles by the run's draw** (ADR-195), so no two are one node at any size: `drawn 1` is the quiet node and
   `drawn 2` the busy one, both rebooting; `drawn 3` crashes, then shuts down, each time back 60 s later; `drawn 4`
   and `drawn 5` send a probe (50 pkt/s) into `drawn 1`'s and `drawn 2`'s EUDs.
3. **Broadcasts, by #420's numbers:** every EUD every 5 s, 64 B (#420's EUD run): the quiet node's longest uptime,
   270 s, numbers about 47 after bridge loop avoidance's hold and its announcer's 2 gratuitous ARPs, fewer than
   batman-adv's window of 64 (`BATADV_BCAST_MAX_AGE`), so its peers drop some of its next instance's (case A). The
   busy node also every 1 s: its shortest uptime, 180 s, numbers 146 after the hold, so its first new broadcast resets
   its peers' window. `checks.sim-scenarios` pins both counts from the schedule.
4. **The schedule:** flows from 90 s (ADR-187); a failure every 90 s from 150 s: reboot of 1, reboot of 2, crash of
   3 (up at +60 s), reboot of 1, reboot of 2, shutdown of 3 (up at +60 s), reboot of 1, reboot of 2, reboot of 1,
   reboot of 2; the run ends 90 s after the last, at 1050 s. 8 reboots, 10 restarts in all (S5.04: about half the new
   OGM numbers look older, 04 §6.1).
   - **150 s:** 60 s of flows first, so the quiet node's peers hold its old numbers.
   - **90 s:** longer than a reboot's return on both bands, about 68 s (2.4 s of reboot, PR #543; `mesh5`'s join
     about 65 s after the boot, 08 §2.2), in the library's 30-s steps: `reroute_s` and `route_switch_s` measure until
     the next event of their kind, on any node (ADR-127, ADR-133), so no failure's sample ends at the next.
   - **Back after 60 s:** within the 200-s neighbour purge, as a reboot is, and before the next failure.
5. **No reboot within 30 s of another** (#421's case B): bridge loop avoidance holds a new node's broadcasts about
   31 s from its new `bat0` (#420), so a peer's window reset cannot come twice in 30 s as the static mesh runs (it
   leaves the avoidance on); #421's experiment `sim-bcast-restart` measures the case with it off.
6. **Measured only, loops too** (amending ADR-187 item 4, which asserts no loops in every scenario): stock batman-adv
   loops for a moment under churn (04 §6.3; the first run, Findings), so node-churn asserts nothing and S5.04 asserts
   no loops with fast repair. In `sim-library`'s summary:
   - each looped second, its originator and path, as `looped` reads the dumps;
   - for each failure, each probe's longest silence from the gap that spans it until the next failure, as `reroute_s`
     measures (for a reboot of its receiver, the stale route to a rebooted node included, which no route metric
     measures since ADR-133 leaves out the routes to the restarted node), and the switch of every route through the
     failed node, as `route_switch_s` measures;
   - for each reboot of the quiet and the busy node, the new instance's broadcasts at every other EUD that was in:
     how many were lost before the first through, when that one was sent after the node was on, and the share.
7. **`dense` carries T7's load:** its group is named `field` with EUDs, and every EUD sends CoT every 30 s, 578 B,
   from 90 s: ATAK-CIV's multicast "Dynamic" rate for a node standing still, in its XML PLI size (ADR-121's
   references; ATAK's own captures show 538–615 B). Its control-share asserts stay; CoT's delivery is measured against
   T7's 99 % (S9.03 reports it at 50 nodes).
8. **ADR-187's finding corrected:** "a restarted node's broadcasts reset its peers' window after 30 s" does not hold
   (#420): its peers drop up to 64 of its new numbers as their window holds them (case A), the 30-s reset protection
   acts only on a second reset (case B), and bridge loop avoidance holds the node's broadcasts the first 31 s.

## Findings
- **Two runs** (5 nodes, `sim-library`, 2026-12-31; stock batman-adv, ELP every 500 ms, ADR-112):
  - **Loops:** the first had two looped seconds (849 s, 1028 s), the second one (579 s), all towards the busy node 5
    between nodes 1 and 2 (1→2→1), each about 66–69 s after one of node 5's reboots: when its `mesh5` rejoined after
    the CAC, node 2 took a `mesh5` route through node 1 while node 1 routed through 2 on `mesh24`; the next second it
    was gone.
  - **The stale route:** after two of node 5's four reboots in each run the probe into its EUD lost 67.1–68.3 s, until
    its `mesh5` was back (the new OGM numbers looked older, 04 §6.1), and every loop came at one of those returns;
    after the others, 21–22 s, ended by the hold below. Routes through a failed node switched in 5–6 s (5 OGM
    intervals, 04 §6.1).
  - **Bridge loop avoidance's hold stops unicast into the restarted node's EUD too:** the probes into node 1 lost
    22.5–25.6 s from about 8 s after each reboot until about 31.7 s after the node was on, the hold's end (#164),
    while the route 4→1 stayed direct. The likely cause, not traced: once the sender's ARP entry for the EUD fails
    its unicast probes, its broadcast request waits for the hold.
  - **Broadcasts:** the busy node lost only those sent during the hold (36–38), at every EUD. The quiet node's new
    instance got none through after its first and last reboot, and after its second and third only at nodes 2 and 5,
    the same in both runs (case A, decided at every hop): nodes 2 and 5 had restarted during node 1's previous
    uptime, so they held none of its old numbers, and node 5 hears node 1 only through 2 and 4. A node that drops a
    number as seen does not forward it, so after the last reboot node 5, restarted at 780 s, got none, as node 2 and
    node 4 dropped them.
  - **dense:** every CoT reached every other EUD (80 of 80).
- **The metrics before** (`skein-sim-model`, origin/main 69915393): `route_switch_s` leaves out the routes to the
  restarted node, `reroute_s` and `route_switch_s` end at the next event of their kind on any node, and `delivered`
  expects every other EUD, those of nodes that are off too. So node-churn spaces its failures, sends probes into the
  rebooting nodes, and its summary counts broadcasts at the EUDs that were in.
- **batman-adv** (kernel master): OGM and ELP numbers start at a random value at each new `bat0`; broadcast numbers
  start at 1, so a new instance's first is 2 (`bcast_seqno`); a neighbour is purged 200 s after it was last seen, an
  originator after 400 s. A clean shutdown closes its peerings (wpa_supplicant's `mesh_mpm_deinit`); a crash leaves
  its stations until they are idle.
- **Other protocols on a restart:** AODV waits `DELETE_PERIOD` (15 s by default) before it sends (RFC 3561 §6.13),
  AODVv2 `MAX_SEQNUM_LIFETIME` (300 s); babeld keeps its sequence number in a file, and without it runs passive for
  3 minutes. batman-adv has none of these: the restart is the baseline to record.
- **Practice:** failures one at a time, spaced past the protocol's recovery (RFC 6413 §8.1.1; Battle of the Mesh V5
  repeats each 3 times); a p95 by nearest rank needs about 59 samples for a 95-% bound, so 10 restarts give a median,
  and a p95 that is the largest sample. Bettstetter (MobiHoc 2002): a random geometric graph is k-connected about when
  its least degree is k; the grid's pin checks it outright.
- **SA load:** ATAK-CIV's multicast reporting defaults to "Dynamic": every 30 s standing still, 20 s slow, 2 s fast;
  its SA datagrams to 239.2.3.1:6969 are XML of 538–615 B. No public SA acceptance number was found; T7's 99 % is the
  plan's.

## Why
- **The grid of `typical`:** a density the library already pins, and the lowest seed with no articulation point is
  the one `typical` uses.
- **Ranks for roles:** distinct by construction, at every size, with no seed search.
- **Spaced failures and probes into the victims:** the metrics measure until the next event of a kind; a probe
  measures the stale route the route metric leaves out.
- **Loops measured, not asserted, here:** stock batman-adv does not meet "no loops" under churn (04 §6.3 says so,
  the run shows it); asserting it would keep the library red until S5.
- **A written schedule, drawn victims** (ADR-195): reviewable; failures in mesh evaluations are chosen, not drawn from
  a session distribution.

## Rejected alternatives
- **60-s spacing (about 12 min):** a reboot's stale route, which lasts until `mesh5` is back (about 68 s), would be
  cut by the next reboot.
- **A long outage past the 400-s originator purge:** about 8 more minutes; partition-merge (#763) splits past it.
- **A reboot within 30 s of another:** cannot show case B with bridge loop avoidance on.
- **No probe, or one:** the stale route to a rebooted node, S5.04's baseline, would go unmeasured, or half of it.
- **CoT every 20 s (`grid-walk`'s) or 258 B (TAK protocol v1):** not what a standing ATAK-CIV node sends.
- **Amending ADR-187 for the values:** the library's ADR keeps its own scope; each part has its own.
- **Keeping `no-loops` asserted, red until S5:** a red library hides the next failure behind a known one.

## Consequences
- **Files:** `sim/scenarios/node-churn.toml`; `sim/scenarios/dense.toml` (its group named, EUDs, CoT);
  `nix/tests/sim-scenarios.py` (pins `no_cut_vertex`, `one_down_at_a_time`, `roles_apart`, `quiet_and_busy`);
  `nix/tests/vm/sim-library.py` (node-churn's and dense's summaries).
- **Plan text:** 08 §2.5 (`node-churn`, `dense`); 12 §5 (S2.14d); ADR-187's finding.
- **Costs:** `sim-library` runs about 18 minutes longer at 5 nodes; at 50 nodes every EUD broadcasting every 5 s is
  about 10 floods a second, each sent 3 times by every node, measured, not judged.
- **Loops:** node-churn judges none until S5.04 (#73), which asserts no loops with fast repair; the library stays
  green with stock batman-adv's transient loops on record.
