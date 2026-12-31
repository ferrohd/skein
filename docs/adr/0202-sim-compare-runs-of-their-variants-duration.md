# ADR-202 `skein-sim compare` compares a run only if it lasts as long as its variant's runs

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-173 item 2 (the runs `skein-sim compare` refuses)
- **Issue / PR:** #787, #796

## Decision
Owner decision of 2026-12-31 (review of #796).
1. **A run is compared only if it lasts as long as its variant's runs.** `skein-sim compare` refuses a run whose
   duration is not that of its variant's run of its size, besides the runs ADR-173 item 2 refuses. It says so:
   `the run in <dir> cannot be compared as a run of variant <variant>: it lasted <s> s, and the variant's runs last
   <s> s`.
2. **The check is part of the proof that the comparisons fit a run:** only `Comparisons::fit` makes a `Comparable`
   (`skein-sim-model`'s `comparison`), which it refuses with `Unlike::Duration`, and only a `Comparable` gives the
   comparisons' values of its run.

## Why
- Each comparison's window (`start_s`, `duration_s`) was checked against the scenario of every variant it names
  (ADR-173 item 1), so it lies within a run of that scenario's duration. A run of another duration was compared all
  the same: a window past its end gave it no data, or fewer samples than its variant's other runs, and its value then
  stood beside theirs as if measured alike.
- A run's scenario is the one in its directory, which can differ from the variant's file after an edit. ADR-173's fit
  covers nodes and flows only (`verdict::fits`, ADR-127), so nothing noticed a changed duration.
- The rule compares two values that the run and the variant's scenario already hold; it adds no threshold.

## Rejected alternatives
- **Check each comparison's window against the run's duration**, refusing a run only when a window starts at or after
  its end: a shorter run whose windows all start in time would still be compared over shorter windows than its peers.
- **Keep such a run, with no data past its end** (the rule before this ADR): the pairs of a comparison would mix runs
  measured over different windows.
- **Add the duration to `verdict::fits`:** that check also decides whether another scenario's asserts can judge a run
  (ADR-127), where another duration only cuts windows short; it is not the comparisons' rule to change.

## Consequences
- `skein-sim-model`: `Comparisons::fit`, `Comparable`, `Incomparable`, `Unlike::Duration`; skein-sim's `compare`
  refuses such a run with the text above (`compare_refuses_a_run_that_lasted_another_time_than_its_variants`).
- 08 §2.6's list of the runs `compare` refuses gains the duration. ADR-173 marked **[Amended by ADR-202: item 2, a run lasts as long as its variant's runs]**.
