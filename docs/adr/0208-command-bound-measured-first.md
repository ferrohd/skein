# ADR-208 radiod's command bound is measured first, before radiod's shell runs a command **[Amended by ADR-223: item 2, the longest measured command, the job and the client's reads after it]**

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-192 item 2 (when the bound is measured: before S3.01m and S3.02, not in S3.04)
- **Issue / PR:** #707 (S3.01s); #47 (S3.04)

## Decision
Owner decision of 2026-12-31; item 5's carrier from the review of #827.
1. **A new row, S3.04d, does S3.04's first part now:** the `wpa_supplicant@` units of `radios.nix`, started and
   stopped over skein-systemd (ADR-186), with their start and stop job durations measured in the `wpa-supplicant` VM
   test. The PR reports the maximum and the p99 of each, and names the number of runs.
2. **The bound is the measured maximum × 2, rounded up to the next 100 ms,** and stays below 5 s (ADR-192 item 2). If
   it would not, the measurement goes back to the owner (`needs-decision`).
3. **Defined once:** a Rust constant whose doc comment cites the measurement; radiod's crate comes only with S3.01m,
   so S3.04d's PR names the crate that holds it (#827: `skein_systemd::COMMAND_BOUND`). The units' `TimeoutStopSec`
   and `JobTimeoutSec` in `radios.nix` are checked to stay at or below it (ADR-192 item 4) by an eval check through
   `nix/fixtures.nix`, so a change on either side fails a check.
4. **S3.01m and S3.02 take it:** S3.01m's unit reads (`Bound::Within`, ADR-199) and S3.02's nl80211 requests run
   within it.
5. **The reference cards measure it again** (ADR-192 item 2's bench), at WPR.2 (09 R.2), where radiod first runs them:
   the `wpa_supplicant@` start and stop jobs, with the units' timeouts raised while measuring so a slower job is timed
   rather than cut, and `COMMAND_BOUND` derived again by item 2's rule. For that run skein-systemd's `unit-job` example
   (S3.04d's measuring tool) takes the bound as an argument instead of using the constant it measures.

## Why
- S3.01m reads the units' state (ADR-196) and S3.02 sends nl80211 requests before S3.04 would have measured anything,
  and ADR-192 item 2 takes the bound from measurement only. Measuring first leaves no provisional value to choose and
  replace.
- The units and their job times need no radiod: skein-systemd (S3.04b, S3.04c) and the `wpa-supplicant` VM test
  exist, and S3.04d depends only on them.
- The margin is the owner's: twice the slowest run seen, which keeps the bound tied to a measurement and below the
  5 s ping interval (ADR-192 item 1).

## Rejected alternatives
- **A provisional value named now,** replaced by S3.04's: a number without a measurement, changed twice.
- **S3.01m's VM test measures the unit-state read:** one connection has one bound for jobs and reads alike, so S3.04
  would replace it anyway.
- **p99 plus a fixed margin:** a second number to choose.
- **The bound in Nix only, passed as an argument:** radiod's paused-time tests need it in Rust.
- **Unbounded until S3.04:** against ADR-192.

## Consequences
- 12 §5: S3.04d (after S3.04c); S3.01m and S3.02 depend on it; S3.04's acceptance takes the bound from S3.04d.
- 09 R.2 (WPR.2): the re-measurement on the reference cards in its DoD. `unit-job` takes a bound argument (S3.04d).
- 07 §8.1. ADR-192 marked.
