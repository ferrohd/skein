# ADR-187 Scenario library v1: one file per scenario, sized by `--nodes`, judged on what stock batman-adv meets **[Amended by ADR-195: items 2 and 3, a chain at 3 to 9 nodes; ADR-201: item 4, node-churn measures loops; a restarted node's broadcasts, the finding corrected]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends 08 §2.5 (the library's names, sizes and splits); 12 §5 (S2.14 split into S2.14a–c;
  S3.06, S4.06); builds on ADR-091 (groups that scale), ADR-092, ADR-127, ADR-133, ADR-134
- **Issue / PR:** #40 (S2.14a); follow-ups #684 (S2.14b), #685 (S2.14c), #49 (S3.06), #64 (S4.06)

## Decision
Owner decisions on #40.
1. **S2.14 is split by what the scenario format can say:**
   - **S2.14a (#40):** the library's home, its check and its experiment, and the scenarios the format says today:
     `cold-start`, `typical`, `dense`, `grid-walk`, `degraded-not-dead` (and `-mesh24`), `marginal-link`,
     `dfs-radar`.
   - **S2.14b:** events, flows and asserts on a group's members, and on members drawn from the run's seed (ADR-092
     item 2 left both to "the task that needs them"); then `chain-k`, whose far end follows `--nodes`, `node-churn`
     (with #40's parameters from #420) and `partition-merge`.
   - **S2.14c:** a true gray zone (item 6).
   - **The longer DFS scenarios** go to the tasks that bring their behaviour: `dfs-radar-exhaust` (radar on every
     pair, `mesh5` down) and `dfs-radar-return` (back to the first pair after the 30-min non-occupancy, ≥ 31 min) to
     S3.06; `dfs-radar`'s judgement of every node's move to S4.06.
2. **One file per scenario, `sim/scenarios/<name>.toml`, named without a size.**
   - A scenario of a density or a behaviour scales with `--nodes` (groups, ADR-091) from `node_count = 5`: 5 nodes in
     a pull request's experiment, 20 in the nightly (S2.16), 50 locally (S2.17). 08's `cold-start-50`,
     `grid-walk-50` and `dense-50` become `cold-start`, `grid-walk` and `dense`/`typical`.
   - A scenario whose point is its paths (the diamond) is a fixed topology of `[[nodes]]`, runs at its own size
     everywhere, and refuses `--nodes`.
3. **Three tiers of evidence:**
   - **CI:** `checks.sim-scenarios` (no VM) loads every file with the sim node's own checks (`skein-sim check
     --node-config`) at its own size and, if it scales, at 5, 20 and 50 nodes, and pins what its comments claim of its
     topology from the link budget (`--links`): the grids are one mesh on `mesh24` at every size, `typical`'s median
     K ≤ 8 at 20 and 50 nodes, `dense`'s ≥ 20 at 50, the diamond's exact links and its attenuations.
   - **The experiment `sim-library`** runs every scenario at 5 nodes in a VM (about 45 min), keeps each run, its
     verdicts and what the scenario measures without judging it; its results go on the pull request.
   - **The nightly** (S2.16) runs them at 20 nodes; 50 locally (S2.17).
4. **Asserts judge only what stock batman-adv and the static mesh meet now, at the plan's thresholds:**
   - T1: `formation_s` ≤ 30 s for every node (it counts `mesh24`'s table, so the CAC stays out, as T1 says);
   - 04 §6: no forwarding loops (`looped`), in every scenario;
   - T11: `control_pct` per band, the mean over a window after both bands run (a share of the window's airtime):
     ≤ 10 % at typical density, ≤ 20 % in the dense case;
   - T24, partly: the radar node's `channel_move_s` ≤ 10 s;
   - the fixed topologies' peers, and that a degraded or marginal station stays a peer.

   The rest is measured, not judged, until its feature comes: T2 (comparisons, S2.14b), T3 and T12 against stock
   (fast repair, S5), T4 (DHCP, S3.11/S3.14), T7 (at 50 nodes), T15 (linkd, S4.08), T16 (gossip, S4), T24's
   whole-mesh move (S4.06).
5. **Values the plan leaves open are derived from criteria written beside them,** checked with `skein-sim check
   --links` and pinned by the check:
   - **In range:** the RSSI hwsim reports (the SNR over wmediumd's −91 dBm, rounded to whole dB) above the band's
     peering threshold, the profile's `rssiThresholdDbm` (04 §4.1: −80 dBm on `mesh24`, −82 dBm on `mesh5`), as
     mac80211 compares it: with wpa_supplicant's peering, a beacon makes a peer candidate only if
     `mesh_rssi_threshold < rx_status->signal` (`ieee80211_mesh_rx_bcn_presp`). With 08 §2.2's placeholders that is
     140 m and 99 m at the median.
   - **K** counts the node itself, as 04 §12 does (K = 8 is 7 peers each): the median node's K, itself and the
     others in range on `mesh24`.
   - **Typical density (K ≤ 8), 90 m:** the narrowest spacing in steps of 5 m whose median K is at most 8 at 20 and 50
     nodes (7 and 8; 85 m gives 9 at 50), the most a typical case holds; `cold-start` and `dfs-radar` stand at it too.
   - **Dense (K = 20), 45 m:** the widest spacing in steps of 5 m whose median K is at least 20 at 50 nodes (an 8 × 7
     grid, most nodes near an edge) with seeds 1 to 3.
   - **grid-walk:** 3–6 km/h with pauses of 0–60 s (08 §2.4's example); a 460-m square, where a leg takes about
     200 s at the settled mean speed of 4.33 km/h, three legs a run; a 65-m start grid that fits 50 nodes in it.
   - **The diamond:** five fixed nodes, every link but 1–2, 1–3, 2–4, 3–4 and 4–5 cut from t = 0, shadowing 0; 2
     nearer than 3. `degraded-not-dead` degrades 1–2 by 10 dB, the smallest whole-dB attenuation that takes it out of
     range on every band; `marginal-link` holds it 1 dB above each threshold (9 dB on `mesh24`, 5 dB on `mesh5`), the
     largest that keep it in range.
   - **Windows** start after the 60-s CAC and `mesh5`'s join (about 66 s), and flows after bridge loop avoidance's
     hold of about 30 s (#164).
   - **Seeds:** the lowest with which a file stands as described at every size (seed 2 for `cold-start` and
     `typical`: seed 1's shadowing leaves the 5-node grid's corner out of range).
   - **CoT in `grid-walk`:** ATAK-CIV's "Dynamic" SA at a walker's pace, every 20 s, 578 B (ADR-121's references).
6. **08 §2.5's `gray-zone` becomes `marginal-link`** (a link held just above the peering threshold), and the gray zone
   itself (Lundgren, Nordström and Tschudin, 2002: broadcasts pass, unicast fails) waits for S2.14c's medium event
   that drops a link's unicast data alone: Skein's batman-adv broadcasts go at 24 Mb/s (04 §4.1), above unicast's
   lowest rates, so a weakened link loses them first, the reverse case. `dense-N` becomes `dense` (K = 20) and
   `typical` (K ≤ 8), T11's two cases. `degraded-not-dead` has a dual-band and a `mesh24`-alone file, as a relay on one
   band halves the path (04 §5).

## Findings
- **The format today** (`skein-sim-model`, origin/main 5ca56b6): groups fill a run to `node_count` or `--nodes`, with
  `chain`, `grid` or `random` placement and `random_waypoint` mobility; events, flows and asserts name `[[nodes]]`
  alone. So a scenario that scales cannot yet aim an event or a flow at a group's member: a chain's far end, a random
  churn target, a partition's relays (S2.14b).
- **Shadowing** (08 §2.2: σ 6 dB on `mesh24`, 8 dB on `mesh5`, one draw per pair and run) spreads K around the median:
  at 90 m and 50 nodes the median node's K on `mesh24` is 8, the extremes 3 and 14.
- **A station at `mesh5`'s threshold is dead to batman-adv** (`sim-library`'s first run, 2026-12-30, with
  `marginal-link` at −82 dBm): wmediumd's error model loses a 100-byte frame at 24 Mb/s (16-QAM ½) with probability
  1.0 at 9 dB of SNR, 0.87 at 10 dB and 0.23 at 11 dB. So no ELP or OGM crossed the link, batman-adv purged the
  neighbour 200 s on (`BATADV_PURGE_TIMEOUT`) and stopped its unicast ELP probes, the idle station expired after
  `mesh_max_inactivity` (30 s), and no beacon at the threshold made it a peer again until the restore. 1 dB above, at
  −81 dBm, enough broadcasts pass to keep the neighbour. `mesh24`'s threshold leaves 11 dB. What a node does with a
  station batman-adv no longer hears is linkd's (S4.08).
- **State of the art:**
  - ns-3 and OMNeT++ size one scenario by a parameter, as ADR-091 does; Battle of the Mesh and the IETF (RFC 6413)
    measure an event and its reversion, repeat runs (3–5 at WBM, more in papers) and discard the start-up;
  - random waypoint with a lowest speed of 0 slows towards 0 (Yoon, Liu and Noble, 2003): `grid-walk`'s lowest speed
    is 3 km/h;
  - batman-adv's own constants set the windows: a throughput step shows half after about 2.6 s of ELP samples, an
    originator is purged after 400 s (so a partition must outlast it, S2.14b), and a restarted node's peers drop up to
    64 of its new broadcast numbers, its first 31 s held besides (#420; corrected by ADR-201, which this finding had
    as a 30-s reset);
  - hostap's hwsim tests bound each DFS phase (CAC, move, no channel left) and skip the non-occupancy wait unless
    asked for a long run, as `dfs-radar-return` will.

## Why
- **One file, every size:** the nightly and the 50-node run use the files CI checks, with no copies to drift.
- **The check is cheap and catches what makes a scenario lie:** a file that no longer loads, a spacing that changes K,
  a diamond that grows a skip link, an attenuation that no longer sits where its comment says.
- **A green library:** asserting a criterion whose feature is missing would make every run red; each red then is news.
- **Reviewable values:** each value has its criterion beside it, and the check pins the criterion, not the number.

## Rejected alternatives
- **A VM test per scenario in CI:** nine more jobs break the 20-job cap (ADR-162).
- **One CI VM job running them all:** 25–40 min on every pull request, the critical path tripled.
- **Every T criterion asserted now:** a red library until S5.
- **K pinned by a `peers` assert:** thresholds do not scale with `--nodes`, and `max_peer_links` (16) is below the
  dense case's K (20): K is contention, not peering.
- **`chain-k` as nine fixed nodes now:** it would never run at 5 nodes; it waits for member targets (S2.14b).
- **The diamond with a filler group,** to accept `--nodes`: the filler adds nothing to the diamond's measurement.
- **The diamond with shadowing:** its paths would be a draw.

## Consequences
- **Files:** `sim/scenarios/` (seven scenarios and a variant); `nix/tests/sim-scenarios.{nix,py}`
  (`checks.sim-scenarios`); `nix/tests/vm/sim-library.{nix,py}` (`experiments.sim-library`).
- **Plan text:** 08 §2.5; 12 §5 (S2.14a–c; S2.15 depends on S2.14a; S3.06's and S4.06's DFS scenarios).
- **Issues:** #40 is S2.14a; #684 (S2.14b) and #685 (S2.14c) are new; #49 (S3.06) and #64 (S4.06) are amended.
- **Risks:** the placeholders of 08 §2.2 decide every spacing; when WPR calibrates them, the check's pins fail and the
  spacings are derived again by the same criteria. A run's kernel randomness (OGM sequence numbers, rate control) is
  not seeded, so two runs of one file differ beyond the scenario's draws.
