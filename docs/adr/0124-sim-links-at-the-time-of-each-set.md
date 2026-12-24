# ADR-124 The simulator's links: each set at the time it is made, never back to an earlier one

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-105 item 3 (the time a tick sets), ADR-107 item 5 (the time a link event sets)
  and ADR-111 item 8 (what `links` counts); 08 §2.3
- **Issue / PR:** #354

## Decision
Owner decisions of 2026-12-24 on #354, after #317 (ADR-108 item 7).
1. **Every set of the links is the link plan at the run's time it is made,** from t = 0: the nodes where their tracks
   put them then, with the events in force then (`Impairments`).
   - **A tick:** the time it runs, not its deadline.
   - **A link event, a jammer and a jammer's end:** the time it is done. On time, that is its own (ADR-107 item 5).
     Late, its own impairment is in force, and so is every other event due by then.
   - **A node going off or on** (ADR-108): the time it does, as before.
2. **What was sent never goes back to an earlier time.** `LinkUpdates` keeps the time its last set was the plan of.
   A set asked for an earlier time is the plan of the kept time instead, and logged at debug level with both times.
   With item 1 this does not happen; it is a guard.
3. **Events due by a set take effect together,** in whatever order the play does them: the first done sets the
   links of them all, and a later one sets only what changed since. It may set none.
4. **The event log keeps its times** (ADR-107 item 7, ADR-111 item 8): `t_s` is the event's time in the scenario,
   and `late_ms` how late it was done. **`links` is the number of directions the event's own set sent.** For a late
   event, a tick or an event done before it may have sent its links already, at a later time than its own: then it
   logs 0. Its count includes the nodes' moves since the set before it.

## Why
- **The defect (#354):** three clocks fed the sets, each monotone but not in order with the others:
  - a link event or a jammer's end set the links of its own time, however late it came;
  - a tick set the links of its deadline;
  - a node's off and on set the links of the real time.

  The play does the work of an event in its loop, and a slow one holds it up (an EUD's veth, a slow medium). Then:
  - **A late event took every moving node back** to its positions at the event's time, undoing the tick before it.
  - **A tick that was due during the hold-up undid the late event.** Its deadline had passed, `tokio`'s interval
    returns it all the same, and it came before the event's time: a cut link came back until the next tick.
  - **A job ending during the hold-up did the same:** a node's on set the real time, then a late event went back.
- **The time it is made** is when the medium changes, so it is the only time a set's links are true. It is also the
  time `skein-sim check --links --at` shows them for: what wmediumd holds at a time is still a function of the
  timeline and that time (ADR-107's *A function of time*).
- **ADR-107's reasons hold:** reroute measurements (T3, T12) take the event's time, `t_s`, as the moment of the cut;
  `late_ms` says how much later the medium changed.
- **A guard in `LinkUpdates`:** every set goes through it, so it is the one place that can keep the links from going
  back, whatever its callers do. A set that would go back is a defect of the play, not of the testbed, so it is logged,
  and the run goes on.

## Rejected alternatives
- **The positions of the time an event is done, with the impairments of its own time** (#354's first proposal): an
  event due between the two, already set by a tick or another event, would be undone, as a restore of the link a late
  cut cuts. No `check --links --at` would show those links, and the plan would need two times.
- **Each set at its own clock, with the guard alone:** a late event would set the links of its own time, behind the
  nodes by as much as it is late.
- **Ending the run on a set that would go back:** the guard makes it harmless, and a run should not end on a timing.

## Consequences
- **Code:**
  - `testbed::events`: `Stage::cue` reads the run's time once, and passes it to `act` and `jam_ends` for their
    lateness and their set; a tick sets the links of `Stage::now`;
  - `testbed::air`: `LinkUpdates` keeps the time of its last set and never goes back from it.
- **Tests:** unit, on a paused clock:
  - an EUD event that holds the play up 300 ms, with a walker and a cut due during it: after each set the medium holds
    the plan at the set's time, the late tick sets nothing, and the cut's row keeps its time and logs 200 ms late;
  - a node coming on during the hold-up sets the late cut's links too, and the cut logs 0;
  - `LinkUpdates` asked for an earlier time sends nothing.
- **VM tests,** unchanged: in `sim-events` and `sim-power` the nodes stand still, so a late event's links are the same
  at its own time and at the time it is done; in `sim-links` a node moves without events, and each tick sets the links
  of the time it runs.
- **Docs:** 08 §2.3; ADR-105, ADR-107 and ADR-111 are marked.
