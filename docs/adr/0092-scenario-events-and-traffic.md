# ADR-092 Scenario events and traffic: every kind with its targets, timelines checked, asserts with S2.13 **[Amended by ADR-107: items 1, 3 and 6; ADR-110: item 1, `probe` and `bulk`; ADR-127: item 5, the asserts; ADR-140: items 1 and 4, `broadcast`; ADR-195: item 2, a group's members as targets, checked at the default size when the file loads; ADR-204: item 3, the link states gain gray (S2.14f)]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** amends ADR-091 items 4 and 7 (what S2.05b adds; `[[assert]]` moves to S2.13); 08 §2.4;
  12 §5 (S2.05b, S2.09, S2.10, S2.13, S6.01)
- **Issue / PR:** #217 (S2.05b)

## Decision
Owner decisions while planning S2.05b.
1. **Every event and traffic kind of 08 §2.4 now, with what it acts on.** The tasks that implement a kind add how
   strongly, how fast and when: S2.09 the strengths of `link_degrade` and `jam_band`, S2.10 the rates, sizes and
   timing of traffic.
   - **Events:** `at_s` (0 ≤ `at_s` < `duration_s`, from the start of the run), `kind`, and:
     - `node_down`, `node_up`, `crash`, `reboot`, `radar`, `uplink_down`, `uplink_up`, `uplink_unreachable`,
       `eud_attach`, `eud_detach`: `node`;
     - `link_cut`, `link_restore`, `link_degrade`: `nodes = [a, b]`, both directions, and `band`; without `band`
       the event acts on both bands;
     - `jam_band`: `node`, `band` and `duration_s`; a jammer near that node's receiver on that band, the one-way
       case ADR-087 makes possible. Without `duration_s` it lasts until the end of the run.
   - **Traffic:** `kind` and:
     - `ptt`: `talkgroup` (1–16, 04 §9), `talkers`, `burst_s`, `every_s`, as 08 had them;
     - `cot`, `geochat`: `from`, a list of nodes;
     - `video_source`: `node`, the node whose camera streams;
     - `video_subscribe`: `node` and `source`; the node's EUD opens `rtsp://10.73.255.254:8554/skein-<source>`
       (07 §7.2);
     - `bulk`: `from` and `to`, two EUDs;
     - `internet`: `from`, an EUD whose traffic leaves through a gateway;
     - `tcp_tls`: `from` and `to`; `to` is a node's EUD or `"internet"`, the TLS test server of 08 §2.1.
2. **Events and traffic name `[[nodes]]` only.** Group members get their IDs when a run is expanded, and a smaller
   run may not have them; a node that does something has a role and a fixed ID. Targets across a group (the random
   failures of `node-churn`, 08 §2.5) come with the task that needs them, drawn with S2.06's seeded generator.
3. **A timeline must be possible.** Events are taken in time order, in file order within one time, and each must fit
   the state its targets are in at that time:
   - **power:** `node_down`, `crash`, `reboot` and `radar` need a running node; `node_up` one that is down or
     crashed;
   - **uplink**, on gateways only (`gateway.uplink_enabled`): `uplink_down` from up or unreachable,
     `uplink_unreachable` from up, `uplink_up` from down or unreachable;
   - **EUD**, on nodes with an `eud`: attach when detached, detach when attached;
   - **link**, per band: cut from normal or degraded, degrade from normal or degraded, restore from cut or degraded;
   - **jammers:** never two at once on one node and band;
   - **radar** needs a node whose settings make it `ground`: only those run `mesh5` (05).
   A refused event changes nothing, so the next events are checked against the state before it.
4. **Traffic must be possible too:**
   - flows at an EUD (`cot`, `geochat`, `video_subscribe`, `bulk`, `internet`, `tcp_tls`) need an `eud` on their
     nodes, attached or not (an EUD may attach later);
   - `internet` and `tcp_tls` to `"internet"` need a gateway in the scenario;
   - a subscription's `source` has a `video_source`, and a node has at most one;
   - lists name each node once, and a flow between two EUDs joins two different nodes;
   - a PTT burst is shorter than its period.
5. **`[[assert]]` moves to S2.13.** 08 names one metric; the assertions engine defines the metrics, their bounds and
   how they are measured, together. Until then `[[assert]]` is an unknown key.
6. **S2.09 runs every event kind** on the testbed, with the strengths of `link_degrade` and `jam_band`; it listed
   only some, and S2.14's scenarios (`node-churn`, `degraded-not-dead`) need the others. The uplink events stay
   placeholders until S6.01 gives the gateways a WAN.
7. **Problems are reported in file order.** The timeline is checked in time order; the report follows the file, as
   a compiler's does.

## Why
- **Targets now:** what a kind acts on does not depend on how it is measured, and the scenario library (S2.14) and
  the checks can then be written once. Strengths and rates are numbers the plan does not give (AGENTS.md: never
  guess); the tasks that measure them define them.
- **`[[nodes]]` only:** every size of a valid scenario is valid, and it is checked when the file is read, at its line.
- **Timelines checked:** an impossible timeline (a running node brought up, a link restored that was never cut) is a
  scenario bug. Unchecked, it surfaces in S2.09's run as a failed or silently skipped event, minutes into a
  simulation.
- **Both bands by default:** a dead link (T3, T12) is the usual case; a single band is the narrower one.
- **A jammer near a node:** ADR-087 lets the two directions of a link differ, which is what noise near one receiver
  does. A jammer with a position and a range needs propagation (S2.07) to mean anything.
- **Asserts later:** one metric gives the shape nothing to stand on.

## Rejected alternatives
- **Only the kinds whose fields 08 defines** (the single-node events, `ptt`, `internet`): the other targets would
  wait for S2.09/S2.10 although they do not depend on what those tasks measure.
- **Any node of the run as a target**, checked when a run is expanded: a scenario could be valid at 20 nodes and
  invalid at 5.
- **Existence and time checks only:** impossible timelines would surface at run time.
- **A jammer area** (`pos`, `radius_m`): needs propagation (S2.07); it can be added then.
- **`band` required on link events:** a dead link would take two events.
- **`[[assert]]` with one metric now:** S2.13 would redesign it.

## Consequences
- **Code:** `skein_sim::scenario` gains `Event`/`Action`, `Traffic` and the timeline and traffic checks; a `Run`
  carries the events and flows; `skein-sim check` prints them.
- **State tables:** each machine is `after(state, change) -> Option<state>`, one exhaustive table tested over every
  pair, rather than AGENTS.md's `may_advance_to(state, state)`: an event names a change, and two changes can end in
  one state (`reboot` and `node_up` both end running).
- **Docs:** 08 §2.4; 12 §5 (S2.05b, S2.09, S2.10, S2.13, S6.01); ADR-091 marked as amended.
