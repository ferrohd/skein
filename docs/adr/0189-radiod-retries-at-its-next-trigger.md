# ADR-189 radiod plans a failed band again at its next trigger, with no backoff

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** none; settles what ADR-183 leaves open: when radiod acts again after an action failed
- **Issue / PR:** #656 (S3.01j), #691

## Decision
Owner decision of 2026-12-30, on reviewing S3.01j's core (#691).
1. **A failed action is not retried on its own.** radiod's core verifies after the shell runs a plan (ADR-175 item 4);
   a band whose action failed stays as observed, down or partly configured, until the next trigger.
2. **The next trigger plans it again,** like any other: an event, a change of the desired state, a lost event, or the
   periodic full observe, at most 60 s later (ADR-183 item 4). The plan comes from the whole desired and observed
   state, as always, never from the failure.
3. **No backoff state** in the core: no count of failures, no growing delay. A band that fails at every trigger is
   tried again at every trigger, and its reason shows in `/status` and the metrics each time.
4. **B16 holds:** a band's failure takes no other band with it (05 §5.4).

## Why
- It is the level-triggered model of ADR-175 and ADR-183: the planner reacts to state, so a failure is a state to plan
  from at the next look, not an event to schedule.
- The bound is T27's radio recovery limit (07 §8.1: "radio ≤ 60 s"), which the periodic observe already guarantees.
- A failing action costs one attempt per trigger at most; docs/plan gives no value for a backoff, and none is needed to
  stay within T27.

## Rejected alternatives
- **A backoff** (growing delays between attempts): a value docs/plan does not have, and state the core would carry for
  no gain within T27's bound.
- **A failed band down until the configuration is applied again:** a transient failure (a driver busy after a reload)
  would need an operator.

## Consequences
- S3.01j (#691): no retry state in `skein-radio-core`; a test pins that the next trigger plans a failed band again.
- S3.01m: the shell runs each plan once and reports its result; it retries nothing itself.
