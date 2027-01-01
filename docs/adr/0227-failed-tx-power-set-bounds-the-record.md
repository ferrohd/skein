# ADR-227 A TX power set that does not report done leaves the record a bound at the higher level, or an estimated level unknown

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-226 items 4 and 6 (the record's level, and when it is unknown) and ADR-225
  item 3 (the level in force is the one radiod set last) (risk:high: TX power)
- **Issue / PR:** #987

## Decision
Owner decision of 2027-01-01 on #987 (option A for both questions, risk:high).
1. **Every failure counts:** a `set-tx-power` that does not report done (`BandResult::Failed` at it), whatever its
   error, may have applied. ADR-192 gives the core no way to tell a timeout from a refusal.
2. **The record after it,** once the run's actions before it are recorded:
   - an exact level (`KnownLevel::Set`) or a bound (`KnownLevel::AtMost`) becomes a bound at the highest of that level,
     the set's level, and the level read back before the set where its reason carries one (`read-back-differs`);
   - an estimated level (`StartedLevel::Estimated`) becomes unknown, `LevelUnknown::SetFailed` (`set-failed`): the
     estimate is no number radiod holds, and it bounds nothing;
   - an unknown level stays unknown, with its reason;
   - radiod's own interface with no level yet (`Applied::InterfaceCreated { tx_power: None }`) gets a bound at the
     set's level.

   Any other action that fails leaves the record as the actions before it did. A start that fails after the set
   before it reported done keeps that set's level as the interface's, exactly (ADR-225 item 3). A failed set is never
   recorded as set (S3.01p).
3. **What follows,** with no change to the planner:
   - the TX-power stop (ADR-225 item 3) takes the bound as the level in force;
   - an unknown level stops the band while its link is unread and its unit may run, `stop: tx-power-unknown
     (set-failed)`, as ADR-226 item 6's do;
   - a record that is not exact gets the formula's level set once its link is read (ADR-226 item 4), and the set is
     planned again at each trigger until it reports done (ADR-189), which makes the record `Set`.
4. **The core's mechanics:** the run report (`Ran`) keeps each band's failed action with its failure, and the record
   takes it after the run's other actions (`Recording::after_failed`).

## Why
- **The gap (#987):** the run report kept only the actions that reported done, so after a set that timed out the
  record kept the older level. A running band at 13 dBm, a set of 15 dBm that timed out, and then an `/apply` to
  14 dBm stopped nothing while its link was unread, though the band may have transmitted at 15 dBm. ADR-226's shell
  bound covers this only through an adoption after a restart; within a run the record has to.
- **Every failure counts:** the core sees an error's label, not its class, and over-counting only makes the stop fire
  more often, the direction ADR-225 accepts. Counting timeouts alone would need a typed failure class from the shell
  in the run report.
- **An estimate becomes unknown:** "the higher of old and new" needs an old number, and the estimate is the plan's
  formula level at the card's maximum, which the record does not hold. Unknown stops the band at most once, and only
  if its link goes unread before a retried set reports done. The case is rare: once ADR-226's shell part hands bounds,
  an adopted band is bounded or unknown, never estimated, which leaves an L5 start (no shipped profile reaches L5).
- **The level read back before the set:** a `read-back-differs` set names the level the driver read back, which was
  in force then and still is if the set did not apply. Leaving it out would put the bound below a level in force,
  against ADR-226 item 1's principle (an upper bound, never an estimate from below).
- **Radiod's own interface with no level yet:** nothing transmits on it before a set reports done, as the start
  follows the set in one run and the shell runs no action after one that fails, so a bound at the set's level is
  enough.

## Rejected alternatives
- **A bound from the planner's estimate** (the level in force it computed for the plan that ran): no stop, but each
  plan would carry each band's level in force into the run report, and the estimate is still no upper bound.
- **Only timeouts count:** see *Why*.
- **Keep the estimate:** an adopted band estimated at 15 dBm whose set of 18 dBm timed out, after an `/apply` back to
  15 dBm, stops nothing, though 18 dBm may be in force.
- **Keep the older level,** as before: the gap above.

## Consequences
- skein-radio-core: `Ran` keeps the failed action; `Recording::after_failed` and `Applied::with_failed_tx_power`;
  `LevelUnknown::SetFailed`; the reconciler's tests of a failed set now expect a bound, and one adopted within a run
  with no bounds handed stops for the bound.
- ADR-226's shell contract is unchanged: its file covers radiod's restarts, the record covers a run.
- 05 §5.4's row for an unread interface; ADR-226 and ADR-225 marked.
