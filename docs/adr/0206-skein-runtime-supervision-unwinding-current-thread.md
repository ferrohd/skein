# ADR-206 skein-runtime: supervised tasks that end the daemon, unwinding release builds, one `current_thread` runtime, sd-notify and tracing-journald **[Amended by ADR-219: item 4, the supervisor keeps its tasks in a `JoinMap`]**

- **Status:** Accepted
- **Date:** 2026-12-31
- **Amends / supersedes:** amends ADR-157 item 2 (`TaskTracker` in skein-runtime); 07 §6.2, §6.3, §8.1
- **Issue / PR:** #44 (S3.01), #658 (S3.01l)

## Decision
Owner decision of 2026-12-31. ADR-081 item 4 asks for an ADR: the async runtime, and two crates that implement a
protocol.
1. **Release builds unwind, and every task is supervised.** `[profile.release]` keeps Cargo's default `panic`.
   A daemon pings the watchdog only while every supervised task runs, and exits with a failure as soon as one ends
   before the stop, whether it returned, failed or panicked. A panic in one HTTP connection ends that connection only:
   tokio catches it, the panic hook logs it, and the daemon goes on.
2. **One `current_thread` runtime per daemon.** No crate enables tokio's `rt-multi-thread`.
3. **sd_notify and journald live in skein-runtime.** `READY=1`, `STOPPING=1` and `WATCHDOG=1` go through the
   `sd-notify` crate (0.5.1, no features) behind a small trait of skein-runtime's, which its tests fake. The ping
   interval is half the unit's `WatchdogSec`, read from `WATCHDOG_USEC` (sd_watchdog_enabled(3)), never a constant.
   Logs go to journald through `tracing-journald` (0.3.2), and to stderr where the journal's socket is missing. Not in
   skein-systemd: it speaks D-Bus through zbus, which #44 keeps out of skein-runtime. Both crates are vetted below
   (ADR-081 item 2).
4. **Supervision:** one supervised task type, `Task<T>` (a stop token and the task's `JoinHandle`; dropped, it tells
   its work to stop), and a daemon's supervisor on tokio's `JoinSet`, which reports each task's end and aborts its
   tasks when dropped. No `TaskTracker`. S3.02f (#665) gets `Task<T>` with `spawn_on`, for the recorder's runtime that
   skein-sim keeps on a thread of its own (ADR-157 item 3).
5. **Shutdown:** a signal (SIGTERM, SIGINT), a task's end or the main loop's return sends `STOPPING=1`, stops every
   task and waits for them all. The unit's `TimeoutStopSec` bounds that drain; skein-runtime has no constant for it.
   Every SSE stream ends at the stop signal.
6. **Metrics:** each daemon's registry is prefixed `skein_<service>_` (`skein_radiod_…`), and errors are counted with
   the label `kind`, the error's `kind()`.
7. **Cargo features `server` and `client`** (ADR-184 item 2), neither on by default, so a client-only binary
   (skeinctl, #283's sampler) compiles no axum.

## Why
- **Unwinding:**
  - Cargo's profile overrides cannot set `panic` for one package, so `panic = "abort"` would abort skein-sim too, whose
    recorders report a panic as their task's `JoinError` (ADR-157 item 3) and which must still tear its testbed down.
  - Unwinding runs `Drop`: `zeroize` wipes the passphrase (ADR-115) and the socket file is removed.
  - A daemon that aborted on a handler's panic could be crash-looped by one request into `StartLimitBurst=5` and a
    reboot (07 §8.1). A connection holds no core state: one task owns the core and `/status` comes from a `watch`
    snapshot (ADR-175 item 5).
  - Tests always unwind (Cargo ignores `panic` for them), so release builds behave as tested.
  - Cost, measured in a throwaway spike (x86_64, axum 0.8.9, tokio 1.55.1, 2026-12-31): about 20 % of binary size; a
    stripped stub daemon on `current_thread` is 1.31 MB unwinding, 1.05 MB with abort.
- **The gate and the exit:** a ping proves only that the loop ran (ADR-192 item 1); tying it to the supervisor also
  stops it when a reader task dies. Exiting at once lets systemd restart the daemon after `RestartSec`, sooner than
  `WatchdogSec` would (T27: a service recovers within 15 s).
- **`current_thread`:** paused-time tests need it (ADR-157 *Findings*), and the spike's resident memory (VmRSS, idle,
  then after 600 requests) was 3.7 → 3.8 MB on `current_thread`, 3.9 → 4.1 MB with one worker, 4.1 → 4.2 MB with four
  (the AM67A's cores) and 4.5 → 4.6 MB with tokio's default (32 workers on that host). Without `rt-multi-thread` the
  binary is 140 kB smaller. The SoM's own numbers come with the bench.
- **`JoinSet`, no `TaskTracker`:** a `TaskTracker` reports no task's end, which the gate needs; a `JoinSet` reports
  each with its id and aborts the rest when dropped, so no task runs detached (ADR-157 item 4).
- **The SSE streams:** in the spike, axum's graceful shutdown never ended while an SSE client stayed connected (still
  waiting after 30 s of virtual time); with each stream ended at the stop, the server drained and no task was left
  alive. axum 0.8.9 waits for every connection task before its serve future ends (`src/serve/mod.rs:296-303`).
- **No drain constant:** only an SSE client or a stalled peer can hold the drain, systemd kills a unit that outlives
  `TimeoutStopSec`, and docs/plan give no second value.
- **The prefix:** the dashboard's aggregate (03 §6.7) and #283's sampler read every daemon's page; a prefix keeps
  their names apart.
- **Vetting** (ADR-081 item 2; the sources and crates.io, 2026-12-31):
  - **sd-notify 0.5.1** (lnicola; MIT OR Apache-2.0; 21 M downloads): `notify` writes the states to
    `$NOTIFY_SOCKET` and returns `Ok` when the variable is unset, as in a run by hand (`src/lib.rs:178-193`);
    `watchdog_enabled` applies sd_watchdog_enabled(3)'s `WATCHDOG_PID` rule (`:489-498`). It reads the environment
    on every call, which a test cannot set without `unsafe` in edition 2024, hence the trait. Its `unsafe` sits in
    functions we never call (`*_and_unset_env`, the fd store). It adds one package; libc is in `Cargo.lock` already.
  - **tracing-journald 0.3.2** (tokio-rs/tracing; MIT; 12 M downloads): journald's native protocol, with the
    priority, `CODE_FILE`, `CODE_LINE` and `SPAN_NAME` fields (`src/lib.rs:74-77`). `Layer::new` fails without the
    journal's socket, hence the stderr fallback. Its `unsafe` is the `memfd` it needs for large entries. It adds one
    package.

## Rejected alternatives
- **`panic = "abort"` in `[profile.release]`:** it covers the whole workspace, so skein-sim would abort mid-run with
  its testbed up; no destructor runs, so nothing wipes the passphrase, and the default `SIGABRT` dumps core with it in
  memory unless the units set `LimitCORE=0`.
- **Abort for daemons only,** from a panic hook or a `daemon` profile: any handler's panic restarts the daemon, which
  a client can turn into a reboot through `StartLimitBurst`; the core-dump and zeroize points stand; the profile also
  costs a second dependency build per CI run.
- **`multi_thread`, with one worker or tokio's default:** production would run otherwise than the paused-time tests,
  with more threads and memory and no gain for this I/O.
- **sd_notify in skein-systemd:** D-Bus in every daemon to send one datagram. **Own sd_notify code** (about 30 lines
  over std's `UnixDatagram`): own code where a vetted crate fits (ADR-081 item 1).
- **stderr with `<N>` prefixes (`SyslogLevelPrefix=`)** instead of tracing-journald: the structured fields are lost.
- **`TaskTracker`:** no end is reported, so nothing gates the ping. **skein-runtime holding S3.02f's thread and
  runtime:** code no daemon uses. **skein-sim keeping its own supervision:** two supervision codes.
- **An in-process drain bound:** a value docs/plan do not give.
- **No prefix:** names may collide in the dashboard's aggregate. **One `skein_` prefix with a `service` label:** the
  label each daemon would write is one the dashboard can add when it aggregates.
- **No features:** every client-only binary compiles axum.

## Consequences
- S3.01 (#44): `Task`, the supervisor, the gated ping, the notifier trait, logging and `run()`; skein-runtime's
  dependency list in `nix/rust.nix` (no netlink, zbus, GStreamer, skein-api, skein-config or skein-passphrase);
  `sd-notify` and `tracing-journald` in `[workspace.dependencies]`; a comment on `[profile.release]` citing this ADR.
- S3.01l (#658): the features, the metrics' prefix and labels, SSE streams that end at the stop. Its SSE client
  becomes S3.01v, before its first consumer.
- S3.01m (#659): radiod's unit bounds its drain with `TimeoutStopSec` (systemd's default while docs/plan set none).
- S3.02f (#665): the recorders on `Task<T>` with `spawn_on`; ADR-157 item 3's thread stays in skein-sim.
- 07 §6.2, §6.3 and §8.1. ADR-157 marked.
