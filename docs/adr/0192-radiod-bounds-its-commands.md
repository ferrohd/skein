# ADR-192 radiod bounds every command below its watchdog's ping interval **[Amended by ADR-208: item 2, the bound measured first, in S3.04d; ADR-211: the reload's task deferred to the first module that reloads]**

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** — (settles how ADR-175 item 5's loop meets `WatchdogSec`, 07 §8.1)
- **Issue / PR:** #707 (S3.01s)

## Decision
Owner decision of 2026-12-31.
1. **The loop that owns the core pings the watchdog** every `WatchdogSec`/2, 5 s with `WatchdogSec=10s` (07 §8.1;
   sd_watchdog_enabled(3) advises half the timeout), and before each command it runs. No other task pings.
2. **Every command the loop runs is bounded** below the ping interval: systemd jobs (skein-systemd's job wait), D-Bus
   method calls (zbus's `method_timeout`), nl80211 requests. A command that exceeds the bound is a failed action with
   the kind `command-timeout`, which the next trigger plans again (ADR-189). The bound is a named constant whose value
   comes from measurement: S3.04's VM test (`wpa_supplicant@` start and stop jobs, maximum and p99) and the T27 bench
   on the reference cards, with a margin; it stays below 5 s.
3. **Work that may outlast the bound runs in a task the loop does not wait on:** the quirk module's driver reload
   (as ADR-184 keeps retries out of the loop that pings).
4. **The units end what radiod stopped waiting for:** `radios.nix` sets the `wpa_supplicant@` units' `TimeoutStopSec`
   and `JobTimeoutSec` at or below the bound, and gives them no device-unit dependency on the interface, which radiod
   creates before it starts the unit.

## Why
- A ping proves only that the code sending it ran (sd_notify(3)). Pinging while a command is pending, or from another
  task, keeps a radiod alive whose loop is stuck, against 07 §8.1 ("only while its main loops are healthy").
- Nothing bounds a command today: skein-systemd waits for `JobRemoved` and its D-Bus calls without a timeout; systemd's
  default start and stop timeouts are 90 s (systemd-system.conf(5)), and NixOS changes neither; a stop runs
  wpa_supplicant's deinit, whose nl80211 commands can each block 2–10 s during an mt76 firmware hang (Linux 7.4
  `mt7915/mcu.c`).
- `TimeoutStartSec` does nothing for these `Type=simple` units, whose start job ends at the fork; wpa_supplicant has no
  `sd_notify`.

## Rejected alternatives
- **Select each command against a ticker, unbounded:** a command stuck forever keeps radiod alive and unhealthy.
- **Ping from another task:** proves only that the runtime schedules a thread.
- **No bound, the watchdog kills radiod:** repeated kills reach `StartLimitBurst=5` within 60 s and reboot the node.

## Consequences
- skein-systemd: a bounded job wait (or bounded by its callers) and zbus's `method_timeout`; a timeout error kind.
- S3.01m: the loop's ping schedule. S3.02: nl80211 requests bounded. S3.03: the driver reload in a task. S3.04: the
  units' timeouts and the measurement that sets the bound.
