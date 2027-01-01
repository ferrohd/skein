# skein-runtime

What the Skein daemons share (ADR-075 item 2, 07 §6.3): a daemon's process around its main loop (`run`), its
supervised tasks and their shutdown, its watchdog, its notices to the service manager and its logs (ADR-157,
ADR-192, ADR-206). The Unix-socket HTTP server and client and the Prometheus helpers join with S3.01l. The root
`AGENTS.md` applies; this file adds to it.

## What it never has
- No netlink, zbus or skein-systemd, GStreamer, skein-api, skein-config or skein-passphrase: a daemon's shell takes
  those itself. No daemon's types. Its dependencies are its list in `nix/pkgs/rust/allowed-deps.nix`
  (`checks.crate-deps`).
- No clock read but tokio's, which paused tests control; no environment read but `sd-notify`'s, behind the
  `Notifier` port and `WatchdogTimeout::from_env`.
- No detached task (ADR-157 item 4): a `Task` dropped requests its work's stop, and a `Supervisor` dropped aborts its
  tasks; no `TaskTracker`, which reports no end.
- No `tokio-util` type in its API: the stop is `Stop`, which a work can only wait for.
- No global subscriber or panic hook but the ones `run` sets, once, for a binary's `main` (`obs-library-facade`).

## Invariants
- One `current_thread` runtime per daemon, dropped in sync code after `block_on` (ADR-157 item 4, ADR-206).
- A daemon's long-lived tasks (readers, the server, retrying clients) go on the daemon's own supervisor and run until
  the stop: an end before it, an error or a panic is the daemon's failure, a `TaskEnd` with the task's name and a
  `kind()`, the first stays reported to every later ask, and the daemon exits with a failure. Release builds unwind,
  so a panic in a task is its end (ADR-206). A `Task` is for a job its owner waits for (a driver reload, ADR-192
  item 3; a recorder, S3.02f).
- Only the main loop pings the watchdog, every half of the unit's `WatchdogSec=` and before each command, and only
  with `Healthy`, the proof every task runs, which only `Supervisor::healthy` makes (ADR-192 item 1). Only the daemon
  makes its supervisor, and only `run` makes an `SdNotify`: no other task can ping. A `WATCHDOG=1` that cannot be
  sent is logged at warn level and is `Pinged::Unsent`, never the daemon's failure (owner decision of 2027-01-01,
  #840; it refines ADR-206 item 1): a transient failure costs one of the two pings per `WatchdogSec=`, not a restart,
  and a socket that stays broken is left to systemd's watchdog, which restarts the daemon at `WatchdogSec=` as an
  exit would. A task's end stays fatal.
- A `Task` keeps its end once seen, so a wait dropped before it loses nothing (#374).
- At SIGTERM or SIGINT the daemon sends `STOPPING=1`, requests the stop and drains every task, however long its
  cleanup takes: the unit's `TimeoutStopSec` bounds it, no constant here (ADR-206). The exit status is a success only
  for that stop with a clean drain.
- Every error implements `skein_common::error::HasKind`, whose `Kind` is a `skein_common::error::Kind` (ADR-216):
  the error's strum `EnumDiscriminants` where it has variants, `kind()` its generated `From`
  (`self.into()`); a kind keyed by something else (`NotifyErrorKind`, by the notice) an exhaustive match. `run`'s own
  errors are `RunError` (`RunErrorKind`: runtime, signals); what it logs that is no error value (panic,
  main-returned) is `RunFailure`.
