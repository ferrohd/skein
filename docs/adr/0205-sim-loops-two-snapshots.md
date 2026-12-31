# ADR-205 The simulator's no-loops counts a loop only if two snapshots in a row show it

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-133 item 4 (`looped`); clarifies, without amending them, ADR-187 item 4 (no
  forwarding loops asserted in the library's scenarios), T12's "no routing loops" (08 §4) and 04 §6.5's "no forwarding
  loops" for the simulator's asserts; 04 §6.3 (the echo window, item 4)
- **Issue / PR:** #812

## Decision
Owner decisions on #812, 2026-12-31.
1. **A loop counts only if it lasts a sampling interval.** `looped`'s sample of a second and an originator is yes
   when that second's snapshot (each node's last dump in it, one a second: ADR-111) runs in a loop towards the
   originator that is the same loop as one the snapshot of the second before ran in:
   - **the same loop:** the two cycles, towards the same originator, share at least two nodes. A loop that turns
     round, or gains or loses a node, is the same loop; a front that moves on pair by pair, {k, k+1} then
     {k+1, k+2}, is not;
   - **the second before:** the snapshot of the previous whole second. A second without a snapshot breaks the row.
   A loop that one snapshot alone shows is not counted. The sample count is unchanged: one per second with dumps and
   originator.
2. **What it judges.** "No routing loops" (T12) and "no forwarding loops" (04 §6.5) are judged in the simulator as
   `looped`'s `rate == 0` with this rule:
   - in `sim-routes`;
   - in the library scenarios that assert it (ADR-187 item 4): 11 of the 12 files in `sim/scenarios/`, `node-churn`
     measuring loops only (ADR-201), `partition-merge` among them (ADR-203). ADR-203's risk that a loop for a moment
     at the merge would fail `no-loops` no longer applies.
   The transient loops of convergence that 04 §6.3 expects in stock batman-adv are tolerated.
3. **Every looped snapshot is logged.** `sim-routes` reads `metrics/originators.csv` once the run has ended and logs
   every second and originator whose snapshot ran in a loop, counted or not, with each of the loop's nodes' dump
   (its time, next hop and band). It does this before it checks skein-sim's verdict of the asserts, so a failure
   shows them. `sim-library`'s summary lists every looped snapshot, counted or not.
4. **Fast repair's echo window is decided with S5.04.** 04 §6.3 says the loop checks of §6.5 cover the window in
   which an echoed OGM could win after the router died. With item 1 they no longer see a loop that lasts less than a
   second, which such an echo's would. S5.04's data-plane counters (TTL exceeded, duplicates; #73), which count the
   loops that packets actually meet, settle which check covers the window.

## Why
- **The flake (#812):** in CI run 52985574652, 1 of `sim-routes`' 765 snapshots looped, around a cut or the restore
  of link 4–7, with stock batman-adv (ADR-170: no fast-repair patch yet). The re-run of the same merge had none. The
  log did not say which second or which nodes, because the test failed before it read the routes.
- **Stock batman-adv loops for a moment.** It changes a route only when an OGM arrives (04 §6.1). Two nodes' tables
  can disagree for as long as an OGM takes to be forwarded and processed, up to the 100-ms aggregation
  (`BATADV_MAX_AGGREGATION_MS`). In the triangle, a cut or the restore reverses the next hops between 1 and 4
  towards 7, so one snapshot can catch 1 → 4 and 4 → 1. 04 §6.3 expects such loops, bounded by the TTL. A sample
  once a second catches one in a few percent of the seconds it spans (estimate, #812).
- **Two snapshots in a row:** a loop in both lasted at least the second between them, against tens of milliseconds
  for a transient loop of convergence. Two is the fewest snapshots that show a loop outlasting the sampling.
- **Two shared nodes:** after a cut, convergence moves hop by hop. Each pair of nodes that briefly disagrees is a
  transient loop of its own, and in a larger mesh successive pairs can loop in successive seconds as the change
  travels, each pair sharing one node with the one before. Two nodes in both loops still send each other the
  originator's traffic: the same loop, whichever way round it goes and whatever node it gains or loses.
- **Seconds in a row:** the snapshots are one a second. Across a second without one, nothing shows that the loop
  lasted through the gap.
- **Logging in the test:** the files stay in the VM, so only the test can show them.

## Rejected alternatives
- **Any loop towards the same originator in two snapshots in a row, whatever its nodes:** it would count a
  convergence front that moves from pair to pair as one lasting loop.
- **Exactly the same nodes:** a loop that gains or loses a node while it lasts would go uncounted.
- **More snapshots in a row:** no number is in docs/plan, and two is the fewest that shows a loop lasting.
- **Judging loops only outside a window after each event:** the window's length is not in docs/plan.
- **A rate bound instead of 0:** the bound is not in docs/plan.
- **Dropping `no-loops` from `sim-routes`,** or keeping it without a threshold: T12 asks for no loops.
- **Re-running on failure:** it hides a loop that does last.

## Consequences
- **Code:** skein-sim-model's `verdict::routes::looped` and the loops it finds (`loops`, each a cycle's nodes;
  `LASTING_LOOP_SHARES`). `nix/tests/vm/sim-routes.py` counts loops with the same rule and logs every looped
  snapshot; `sim-library.py` labels its list of them.
- **Tests:** unit tests of the loops of a snapshot; of a loop counted only when the second after has the same loop
  (the same nodes either way round, one that loses or gains a node: counted; one that is gone, a front moving on pair
  by pair, one moved to other nodes, the same nodes towards another originator, two seconds later: not counted); of
  each node's last dump in its second; of both snapshots in the window. VM `sim-routes`.
- **Docs:** 08 §2.4 (`looped`) and §4 (T12, `sim-routes`); 04 §6.3 and §6.5; ADR-133 is marked.
- **Follow-up:** #73 (S5.04) is told it settles the echo window's check (item 4).
