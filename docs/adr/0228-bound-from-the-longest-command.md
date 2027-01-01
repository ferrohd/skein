# ADR-228 radiod's command bound comes from the longest measured command: the job and the client's reads after it

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** amends ADR-208 item 2 (what the rule takes: the longest measured command, not the job
  alone)
- **Issue / PR:** #47 (S3.04); the strict reviews of PR #827 (S3.04d)

## Decision
Owner decision of 2027-01-01 on #827.
1. **The bound comes from the longest measured command.** A command is a `wpa_supplicant@` start or stop as
   skein-systemd runs it for radiod, from its first request to its answer: the job, and for a stop the client's reads
   after it, the service's `Result` among them. ADR-208 item 2's rule is otherwise unchanged: twice the longest, rounded
   up to the next multiple of 100 ms, below the watchdog's ping interval of 5 s. The Rust constant is
   `LONGEST_MEASURED_COMMAND` in skein-systemd, whose doc comment cites its CI run; `COMMAND_BOUND` is computed from it.
2. **A stop pins the service for its result read.** skein-systemd references the unit (`RefUnit`) before the stop job
   and drops the reference (`UnrefUnit`, sent without waiting for a reply, its failure never replacing the stop's
   outcome) after the read, and after a stop or a read that failed too. systemd unloads no
   unit a client references (`unit_may_gc`'s `bus_track` count, `src/core/unit.c`; `method_ref_unit`,
   `src/core/dbus-manager.c`; systemd v262.2), so the result read is the run's own. A stop that outlasts its bound is
   dropped at its deadline with the reference held, and systemd drops it when the client leaves the bus
   (`bus_unit_track_handler`, `src/core/dbus-unit.c`).
3. **The measurement of S3.04d:** 76.7 ms, a stop of `mesh24` joined to its peer, of 20 starts and 20 stops of each
   band in the `wpa-supplicant` VM test (CI run 53140505096). The bound stays 200 ms.

## Why
- radiod's loop waits for the whole command, and ADR-192 item 2 bounds what the loop waits for: the measurement that
  sets the bound has to cover the same span. S3.04d's first runs timed the stop job alone, 54.4 ms and 55.2 ms; with
  its result read after it a stop took up to 78.9 ms (CI run 53134712069), and pinned 76.7 ms.
- A stop job ends `done` whether the service exited or systemd killed it at its `TimeoutStopSec`; only the service's
  `Result` tells them apart, and radiod needs it (a kill is logged and counted, S3.04). Unpinned, a unit that stopped
  cleanly may be unloaded before the read, and systemd loads it anew to answer, whose `Result` is the default
  `success`: right by the rule that systemd keeps failed units loaded (`CollectMode=inactive`), but inferred, and wrong
  for any unit that sets `CollectMode=inactive-or-failed`.
- With the units' shipped timeouts, `JobTimeoutSec` and `TimeoutStopSec` at the bound (ADR-192 item 4), the stop that
  makes systemd kill the service does not read the kill: the job's timer, armed when systemd installs the job
  (`job_start_timer`, `src/core/job.c`), and radiod's deadline end that command before `TimeoutStopSec` fires. The two
  fire milliseconds apart, so the command ends as `command-timeout` or as `job-failed` with the job result `timeout`,
  whichever the client sees first, and radiod treats both alike (S3.04): the kill shows on its next command, whose stop
  of the failed unit reads `timeout`. The pinned read matters there, and wherever a stop outlives the kill.

## Rejected alternatives
- **The job alone, as ADR-208 item 2 measured it:** the reads after it would run outside the measurement that bounds
  them.
- **`CollectMode=inactive` pinned in the unit and checked through `nix/checks/rust-fixtures/fixtures.nix`, the
  result read from a reloaded unit:** correct only while that setting holds, and the result is inferred rather than
  read.
- **The result from `PropertiesChanged` signals:** a second stream the client must keep reading (skein-systemd's
  `AGENTS.md`), for a value one read gives.

## Consequences
- skein-systemd: `LONGEST_MEASURED_COMMAND` (was `LONGEST_MEASURED_JOB`); `stop` pins a service with
  `RefUnit`/`UnrefUnit` and returns `Stopped`. `RefUnit` needs the authorisation a start needs
  (`bus_verify_manage_units`), which root has; an unprivileged radiod would need it granted.
- 07 §8.1 states the bound and the measured commands. ADR-208 marked.
- The T27 bench (ADR-208 item 5) measures commands, not jobs.
