# ADR-205 The simulator's no-loops counts a loop only if two snapshots in a row show it

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-133 item 4 (`looped`); clarifies T12's "no routing loops" (08 §4) and 04 §6.5's
  "no forwarding loops" for the simulator's asserts
- **Issue / PR:** #812

## Decision
Owner decision on #812, 2026-12-31.
1. **A loop counts only if it lasts a sampling interval.** `looped`'s sample of a second and an originator is yes
   when that second's snapshot (each node's last dump in it, one a second: ADR-111) runs in a loop towards the
   originator that the snapshot of the second before also ran in:
   - **the same loop:** the same nodes on the cycle, towards the same originator, in whatever order they go round;
   - **the second before:** the snapshot of the previous whole second. A second without a snapshot breaks the row.
   A loop that one snapshot alone shows is not counted, nor is one that moves to other nodes from one second to the
   next. The sample count is unchanged: one per second with dumps and originator.
2. **T12 and 04 §6.5 in the simulator.** "No routing loops" (T12) and "no forwarding loops" (04 §6.5) are judged as
   `looped`'s `rate == 0` with this rule, in `sim-routes` and in every scenario that asserts it (`partition-merge`,
   ADR-203). The transient loops of convergence that 04 §6.3 expects in stock batman-adv are tolerated. S5.04's
   data-plane counters (TTL exceeded, duplicates; #73) still count the loops that packets actually meet.
3. **Every looped snapshot is logged.** `sim-routes` reads `metrics/originators.csv` once the run has ended and logs
   every second and originator whose snapshot ran in a loop, counted or not, with the loop's nodes and their next
   hops. It does this before it judges skein-sim's verdict, so a failure shows them.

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
- **The same nodes:** after a cut, convergence moves hop by hop. Each pair of nodes that briefly disagrees is a
  transient loop of its own, and in a larger mesh successive pairs can loop in successive seconds as the change
  travels. A loop of the same nodes towards the same originator in both snapshots is one loop that lasted. Which way
  round its nodes go does not change which nodes' traffic it traps.
- **Seconds in a row:** the snapshots are one a second. Across a second without one, nothing shows that the loop
  lasted through the gap.
- **Logging in the test:** the files stay in the VM, so only the test can show them.

## Rejected alternatives
- **Any loop towards the same originator in two snapshots in a row, whatever its nodes:** it would count a
  convergence front that moves from pair to pair as one lasting loop.
- **More snapshots in a row:** no number is in docs/plan, and two is the fewest that shows a loop lasting.
- **Judging loops only outside a window after each event:** the window's length is not in docs/plan.
- **A rate bound instead of 0:** the bound is not in docs/plan.
- **Dropping `no-loops` from `sim-routes`,** or keeping it without a threshold: T12 asks for no loops.
- **Re-running on failure:** it hides a loop that does last.

## Consequences
- **Code:** skein-sim-model's `verdict::routes::looped` and the loops it finds (`loops`, each a cycle's nodes).
  `nix/tests/vm/sim-routes.py` counts loops with the same rule and logs every looped snapshot.
- **Tests:** unit tests of the loops of a snapshot, and of a loop counted only when the second after has it too: of
  the same nodes (counted, either way round), gone, moved to other nodes, of the same nodes towards another
  originator, and two seconds later (none counted); its snapshots both in the window. VM `sim-routes`.
- **Docs:** 08 §2.4 (`looped`) and §4 (T12, `sim-routes`); 04 §6.5; ADR-133 is marked.
