# ADR-213 gray-zone: the diamond's link gray for five minutes, on two bands and on one; a gray link is a route-switch cause

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-133 (item 4: `route_switch_s` follows `link_gray`) and ADR-204 (item 6: the
  scenario's times and its `mesh24` variant); 08 §2.5; 12 §5 (S2.14g)
- **Issue / PR:** #810 (S2.14g)

## Decision
Owner decisions on #810, 2027-01-01.
1. **Two files on ADR-187's diamond:** `gray-zone` (both bands) and `gray-zone-mesh24` (`uas`: `mesh24` alone), as
   `degraded-not-dead` has. On one band each relay halves a path's throughput (batman-adv's forward penalty on one
   wireless interface, 04 §5), so the path through relay 3 scores about a quarter of a link's, near the gray link's
   estimate: where the gray zone holds a route.
2. **The times, `marginal-link`'s** (T15's other scenario): a probe 1 → 5 from 90 s (ADR-187); `link_gray` 1–2 on
   every band both run at 120 s, 30 s of steady flow after; `link_restore` at 420 s, five whole minutes for T15's
   changes per minute; the run ends at 480 s, a minute to see the route come back.
3. **`route_switch_s` follows `link_gray`** (amending ADR-133 item 4): a gray link of a–b takes a's routes through b
   and b's through a off their way, on the event's band if it has one, as `link_cut` and `link_degrade` do. S4.08
   (linkd) and S5.04 can assert the time to leave a gray link; here it is measured.
4. **One probe, 1 → 5,** as the other diamonds.
5. **Asserted:** no loops (04 §6, ADR-205); the diamond's peers (node 1 has 2 from 90 s to 120 s); the gray station
   still a peer (node 1 has at least 2 through the gray link). **Measured only** (ADR-187 item 4), in `sim-library`'s
   summary: node 1's route to 5 over time and its changes; through the gray link, when the route left relay 2
   (`route_switch_s`'s sample) and when it came back, its changes per minute (T15), the probe's delivered share and
   silences, node 1's failed frames to 2, and batman-adv's estimate of neighbour 2 at node 1.
6. **`checks.sim-scenarios` pins:** the diamond's links; 1–2 gray both ways on every band its nodes run, in range, at
   the start, the middle and the end of the window, and no longer gray at the restore; the window whole minutes, at
   least five; the probe flowing at least 30 s before it and 60 s after.

## Findings
- **The first run** (5 nodes, `sim-library`, 2027-01-01, alone on the host; stock batman-adv, ELP every 500 ms, OGM
  every 1 s; Linux 7.4): no loops; every assert held.
  - **Both bands:** node 1's route to 5 left relay 2 after 8 s, to relay 3 on `mesh5`, and came back 16 s after the
    restore; the probe lost 7.72 s at the start and delivered 97.4 % through the gray link; one route change in five
    minutes (0.2 a minute). The route via 2 scored 39.4 Mb/s (its bottleneck beyond relay 2) and via 3 31.2 Mb/s: the
    gray link's estimate crossed 31.2 Mb/s after 8 s of failing frames, and stayed about 5.8 Mb/s (at most 18.6) once
    only ELP's unicast probes tried it. After the restore the route came back when via 2 scored more than via 3 again.
  - **`mesh24` alone: the gray zone held the route for four minutes.** Node 1's route to 5 stayed on the gray link until
    360 s, 240 s after it turned gray, and the probe delivered 20.0 % (a 239.96-s silence); node 1 failed 49.9 frames
    a second to 2 (12 177 in all). batman-adv's estimate of neighbour 2 stayed between 13.1 and 64.0 Mb/s (median
    29.3 Mb/s, 130–350 s) while the probe's frames kept minstrel sampling: mac80211's fallback takes the last transmit
    rate, a sampled one too (the station's expected throughput read 5.9 to 237.4 Mb/s). Both routes scored 13.0 Mb/s,
    the halved path's bottleneck beyond the first hop, so the gray first hop lost nothing until its estimate fell below
    13 Mb/s; batman-adv keeps its router on a tie. It fell from 41.2 Mb/s at 340 s to 12.2 Mb/s at 359 s, the route
    moved to relay 3 at 360 s, and with the probe gone the estimate sank to 5.8 Mb/s. After the restore it came back to
    51.8 Mb/s, yet both paths scored 13.0 Mb/s again: the route stayed on relay 3.
  - **So two expectations of ADR-204 do not hold under traffic:** the gray link's estimate floors at 5.8 Mb/s only
    when little but ELP's probes tries it, and batman-adv's minimum over the hops hides a gray first hop as long as the
    path's bottleneck lies beyond it. linkd's gray-zone control (04 §13: block on a failure ratio above 50 % for 3 s)
    would have seen 50 failed frames a second within the first seconds.
- **`route_switch_s`:** a route that moves to another band through the same gray relay has not switched, as the event
  names no band (the verdict's test); the summary reads the same from the dumps.

## Why
- **Both files:** the variant is where the gray zone bites; without it the scenario would show only the clean switch.
- **`marginal-link`'s times:** T15's per-minute rate over whole minutes, with the same margins as its other scenario.
- **A route-switch cause:** the time to leave a gray link is T15's and S4.08's measure; the verdict already follows the
  routes over a link.

## Rejected alternatives
- **A one-minute gray link** (`degraded-not-dead`'s times): too short for a per-minute rate; here it would have ended
  before the `mesh24` route moved.
- **Both bands only:** the stuck route, the finding, would not show.
- **`route_switch_s` still refusing `link_gray`:** the summary would measure it alone, and later asserts could not.
- **A probe back, 5 → 1:** node 1's route through the gray link is the one the diamonds measure.

## Consequences
- **Files:** `sim/scenarios/gray-zone.toml`, `gray-zone-mesh24.toml`; `skein-sim-model` (`SwitchCause::LinkGray`, the
  verdict's test); `nix/tests/sim-scenarios.py` (the `(gray)` form, `gray_link_held`); `nix/tests/vm/sim-library.py`
  (the gray zones' summary).
- **Plan text:** 08 §2.5 (`gray-zone`); 12 §5 (S2.14g).
- **Costs:** `sim-library` runs two 8-minute scenarios more.
- **Risks:** the `mesh24` route's stay depends on minstrel's samples, which vary from run to run; the summary says
  when it moved each time.
