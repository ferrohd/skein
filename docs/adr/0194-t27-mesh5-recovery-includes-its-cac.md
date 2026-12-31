# ADR-194 T27's radio recovery bound for mesh5 includes its CAC

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends the radio recovery bound of 03 §5, 07 §8.1 and 08 §3 T27
- **Issue / PR:** #706, #707 (found by their research)

## Decision
Owner decision of 2026-12-31. After a driver reload, a radio is recovered within 60 s on `mesh24`, and within 60 s plus
its CAC on `mesh5` (the profile's `cacS`, 05 §3.4: 60 s on etsi; EN 301 893 Table D.1 sets 10 min only for
5600–5650 MHz, where etsi has no pair).

## Why
A driver reload makes a new wiphy whose DFS channels start usable, not available (Linux 7.4 `reg.c`), so `mesh5` runs
its CAC again before it transmits (05 §3.4, as 03 §5 already says); a 60 s CAC cannot fit in a 60 s bound for the whole
recovery.

## Rejected alternatives
- **A Decide row for later:** the bound is impossible as written, and both values it needs are in the plan.

## Consequences
03 §5, 07 §8.1 and 08 §3 T27 amended; T27's VM, WPR and bench runs judge `mesh5` against the new bound.
