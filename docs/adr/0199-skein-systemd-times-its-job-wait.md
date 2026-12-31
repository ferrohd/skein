# ADR-195 skein-systemd times its job wait with tokio; skein-sim alone waits as `systemctl`

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-186 (item 2, skein-systemd's dependency list)
- **Issue / PR:** #707 (S3.01s)

## Decision
Owner decisions of 2026-12-31.
1. **skein-systemd's dependency list gains `tokio` with its `time` feature** (`nix/rust.nix`, `checks.crate-deps`),
   which times each command: `tokio::time::timeout` around the job wait and the D-Bus calls of a command.
2. **A connection takes a `Bound`:** `Within(d)`, `d` longer than zero, bounds each command, its job and its calls
   together, by `d`, and each D-Bus call of the connection by `d` (zbus's `method_timeout`); `AsSystemctl` waits as
   `systemctl` does: each D-Bus call at most sd-bus's default method call timeout, 25 s
   (sd_bus_set_method_call_timeout(3): "a predefined method call timeout of 25 seconds" unless `$SYSTEMD_BUS_TIMEOUT`
   sets another; `BUS_DEFAULT_TIMEOUT` in systemd 262.2), and a job until it ends, which the unit's own timeouts
   bound. A command out of time fails with `SystemdError::Timeout`, kind `command-timeout` (ADR-192 item 2), a D-Bus
   call's zbus `TimedOut` included; a job systemd reported failed stays `job-failed`, its explanation sought only until
   the command's deadline. The job is not cancelled, and a late `JobRemoved` reaches no later command.
3. **Only skein-sim passes `AsSystemctl`;** radiod passes `Within` with ADR-192's bound (S3.04). The rule is stated in
   skein-systemd's `AGENTS.md` and docs; no check enforces it.

## Why
- ADR-192 item 2 bounds every command radiod's loop runs, systemd jobs and D-Bus calls among them; zbus bounds only
  method calls (its `method_timeout`), and its timer is private, while a job ends with a signal.
- No new package: zbus's `tokio` feature already builds tokio with `rt`, `net`, `time` and `sync` (zbus 6.11.1), so
  the dependency adds nothing to `Cargo.lock` or to any binary.
- tokio's timer is what paused-time tests control (`#[tokio::test(start_paused = true)]`, AGENTS.md *Time is a
  parameter*), so the bound is tested against the recorded `JobRemoved` transcript without real sleeps.
- skein-sim has no watchdog and no measured bound for its containers and wmediumd; `systemctl` waits for its jobs with
  no bound of its own (`sd_bus_wait(bus, UINT64_MAX)`, systemd 262.2 `src/shared/bus-wait-for-jobs.c`), its calls
  with sd-bus's default, so `AsSystemctl` keeps skein-sim's waits as they were and bounds its D-Bus calls by a value
  systemd defines.

## Rejected alternatives
- **The callers bound the wait** (ADR-192's "or bounded by its callers"): each consumer wraps every command in its own
  timer, and `command-timeout` becomes each consumer's error instead of skein-systemd's.
- **`futures-timer`:** a new crate for a timer the tree already builds.
- **A bound for skein-sim from the units' timeouts plus a margin, or from its scenario:** a margin docs/plan does not
  give, nixpkgs' values copied where they can drift, or a format change, for a tool that has no watchdog.

## Consequences
- skein-systemd: `Bound`, `Systemd::connect(bound)`, `SystemdError::Timeout`; its `AGENTS.md`; 07 §6.3's row.
- skein-sim connects with `AsSystemctl`.
- 12 §5: S3.04's acceptance says radiod passes a `Within` bound. ADR-186 marked **[Amended by ADR-195]**.
