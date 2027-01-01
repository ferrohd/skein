# skein-runtime

What the Skein daemons share (ADR-075 item 2, 07 §6.3): supervised tasks and their shutdown (ADR-157, ADR-206). The
watchdog gating, `sd_notify`, journald logging and `run()` join with S3.01, the Unix-socket HTTP server and client and
the Prometheus helpers with S3.01l. The root `AGENTS.md` applies; this file adds to it.

## What it never has
- No netlink, zbus or skein-systemd, GStreamer, skein-api, skein-config or skein-passphrase: a daemon's shell takes
  those itself. No daemon's types. Its dependencies are its list in `nix/rust.nix` (`checks.crate-deps`).
- No clock read but tokio's, which paused tests control.
- No detached task (ADR-157 item 4): a `Task` dropped requests its work's stop, and a `Supervisor` dropped aborts its
  tasks; no `TaskTracker`, which reports no end.
- No `tokio-util` type in its API: the stop is `Stop`, which a work can only wait for.

## Invariants
- A daemon's long-lived tasks (readers, the server, retrying clients) go on the daemon's own supervisor and run until
  the stop: an end before it, an error or a panic is the daemon's failure, a `TaskEnd` with the task's name and a
  `kind()`, and the first stays reported to every later ask. Release builds unwind, so a panic in a task is its end
  (ADR-206). A `Task` is for a job its owner waits for (a driver reload, ADR-192 item 3; a recorder, S3.02f).
- Only the daemon makes its supervisor, and only `Supervisor::healthy` makes a `Healthy`, the proof every task runs,
  which the watchdog's ping takes (ADR-192 item 1); both stay in this crate.
- A `Task` keeps its end once seen, so a wait dropped before it loses nothing (#374).
- The shutdown's drain waits for every task, however long its cleanup takes: the unit's `TimeoutStopSec` bounds it,
  no constant here (ADR-206).
