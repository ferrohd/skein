# ADR-133 Routing metrics for asserts: formation, route switches, route changes and loops from the nodes' best routes **[Amended by ADR-134: item 1, S2.13d's metrics; ADR-205: item 4, `looped`; ADR-213: item 4, `route_switch_s` follows `link_gray`]**

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-127 items 1 (S2.13c split into S2.13c and S2.13d; T23 moves to S6.06) and 2
  (the selectors `node` and `originator`, and `event` for `route_switch_s`); 08 §2.4, §4; 12 §5 (S2.13c, S2.13d,
  S2.14, S6.06)
- **Issue / PR:** #384 (S2.13c)

## Decision
Owner decisions while planning S2.13c.
1. **S2.13c in two parts:**
   - **S2.13c:** the routing metrics of this ADR.
   - **S2.13d:** the link and channel metrics (`peers`, `on_channel`, `channel_mhz`, and `channel_move_s`, EN 301
     893's Channel Move Time, for T24), and `frames`: a band's frames of an airtime category each second, with a
     `fragment` category split out of `data` (amending ADR-113 then) for T25 and T7. Fragments are counted on the air
     rather than by batman-adv's `frag_*` counters, which only `ethtool -S` reads (an ioctl, so unsafe code, which the
     workspace denies).
   - **T23's** gateway and default-route switch comes with S6.06, once S6.01–S6.03 give the run a WAN and the
     clients a selected gateway.
2. **The source:** `metrics/originators.csv`, each node's best route to each originator at each dump, one a second
   (ADR-111). A route is its next hop and the band it goes out on. Every row of one dump has its time, so a time is
   as fine as the sampling: measured from an event to the first dump that shows the change. A route to or through an
   address that is no node's is left out. `events.csv` gives what each event acted on: a link event's two nodes, any
   other event's node, and the band it acted on alone.
3. **Selectors,** named as the file's columns: `node`, whose table, and `originator`, the route's destination;
   `[[nodes]]` only.
4. **The metrics,** each within the assert's window:
   - **`formation_s`** (T1): per node, the time from the window's start to its first dump with a route to every other
     node of the run; infinite if none has. A node that comes up later is judged by an assert whose window starts at
     its `node_up`.
   - **`route_switch_s`** (T3, T12): for each event of the kind in the window, each route that went over what it acted
     on at the node's last dump before it. The sample is the time from the event's start to the first dump that shows
     the route another way (another next hop or band), until the next event of the kind or the window's end; infinite
     if none does. A route that only vanishes has not switched.
     - `link_cut`, `link_degrade` of a–b: a's routes through b and b's through a, on the event's band if it has one;
     - `crash`, `node_down`, `reboot` of n: every other node's routes through n, to originators other than n;
     - any other kind is refused when the scenario loads.
   - **`route_changes_per_min`** (T15): per node and originator it has a route to, the changes of the route between
     two dumps in a row that hold it, per minute of the window. A route lost and found again the same way has not
     changed.
   - **`looped`** (rate, T12): each second and originator, whether the next hops of each node's last dump in that
     second, followed from some node, come back to a node before reaching it. The dumps of a second answer a few
     milliseconds apart, so a loop that lasts less may be seen or missed.
5. **The VM test `sim-routes`:** three nodes in a triangle, whose strongest link is cut, restored and cut again, then
   the node every rerouted route goes through crashes: the assert of the crash's switches is built to fail.

## Findings (2026-12-24)
- **`sim-routes`:**
  - Every table held both other nodes 6–7 s after t = 0.
  - After each cut of link 4–7 on both bands, every route over it went through node 1 within 5–6 s. wmediumd drops
    the cut link's frames, so minstrel's estimate, and batman-adv's ELP throughput with it, falls.
  - No loop in any of 762 snapshots (each second, towards each node).
- **Shadowing:** of three links 100 m long, seed 1 draws one 12 dB below another on `mesh5` (`skein-sim check
  --links`). The routes between its ends go through the third node, so the test cuts the strongest link instead.

## Why
- **Routes beside `reroute_s`:** RFC 6412 and RFC 6413 measure the data plane's loss of connectivity, which
  `reroute_s` gives with a probe flow between two EUDs (ADR-127), apart from the control plane's convergence. The
  tables give the latter for every route of the run, with no flows and no EUDs.
- **A vanished route has not switched:** a destination that cannot be reached has not been rerouted; T12 asks how
  soon traffic goes another way.
- **T12's kinds alone:** a dead link, a degraded link and a crash take a known link or node off routes. What a
  jammer or a radar does to routes depends on the band and the channel, which S2.13d's metrics judge.
- **Per minute:** T15's unit.
- **Snapshots for loops:** T12 asks for none; batman-adv's tables are the only view of every next hop at once.
- **The files' column names:** an assert reads as the file it is judged by.

## Rejected alternatives
- **Route switches from probe flows alone:** a flow between every pair, at EUDs on every node.
- **A vanished route as switched:** see *Why*.
- **Losses and returns as route changes:** a loss shows only while the node holds other routes, so the count would
  depend on the rest of its table.
- **Formation from each node's power-on:** an assert's window says the same, explicitly.
- **batman-adv's fragment counters for T25:** see item 1.
- **T23 now:** no gateway selects anything before S6.

## Consequences
- **Code:**
  - `skein-sim-model`: the metrics `formation_s`, `route_switch_s`, `route_changes_per_min` and `looped`; `Routes`
    and `SwitchCause`; `RouteSample`, and what a `PlayedEvent` acted on (`Acted`); `verdict::routes`.
  - `skein-sim`: `originators.csv`'s reader beside its writer; `events.csv`'s reader gives each event's targets.
- **Tests:** unit tests of each metric on hand-made dumps and of the refusals; `skein-sim assess` on a hand-made
  `originators.csv`; the new VM test `sim-routes`.
- **Docs:** 08 §2.4, §4; 12 §5 (S2.13c, S2.13d, S2.14, S6.06); ADR-127 is marked.
