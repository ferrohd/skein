# skein-runtime

What the Skein daemons share (ADR-075 item 2, 07 §6.3): a daemon's process around its main loop (`run`), its
supervised tasks and their shutdown, its watchdog, its notices to the service manager and its logs (ADR-157,
ADR-192, ADR-206); its API on its Unix socket and its metrics (feature `server`), and its requests to another
daemon's API (feature `client`, ADR-184). The root `AGENTS.md` applies; this file adds to it.

## What it never has
- No netlink, zbus or skein-systemd, GStreamer, skein-api, skein-config or skein-passphrase: a daemon's shell takes
  those itself (skein-api only in its tests: a normal dependency would put the passphrase's code into every client,
  ADR-198 item 5). No daemon's types: the bodies are generic (`Serialize`, `DeserializeOwned`). Its dependencies are
  its list in `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`).
- No axum or prometheus-client without the feature `server`, no hyper client or skein-http without `client` (ADR-206
  item 7): neither is on by default, so a client-only binary compiles no axum. `checks.cargo-features` lints none,
  each alone, and documents both, warnings denied. axum's, hyper's and prometheus-client's types stay inside (hyper's
  errors behind `TransportError`), but the daemon's own routes (`Api::routes`) and their `Router`, which the shells
  write (ADR-184 item 1), `StatusCode` and `Method` (http 1.x, re-exported), and skein-http's `StrongETag` and
  `Precondition` (ADR-222), the one strong tag the daemons share; no entity tag of its own.
- No clock read but tokio's, which paused tests control; no environment read but `sd-notify`'s, behind the
  `Notifier` port and `WatchdogTimeout::from_env`; `RUST_LOG`, which `run`'s logging reads once (ADR-218); and
  `RUST_BACKTRACE` and `RUST_LIB_BACKTRACE`, which std's `Backtrace::capture` reads once and caches (the panic hook).
- No detached task (ADR-157 item 4): a `Task` dropped requests its work's stop, and a `Supervisor` dropped aborts its
  tasks (tokio-util's `JoinMap`, keyed by the tasks' names, ADR-219); no `TaskTracker`, which reports no end. Two
  tasks of one name on a supervisor are a bug: `spawn` panics.
- No `tokio-util` type in its API: the stop is `Stop`, which a work can only wait for.
- No global subscriber or panic hook but the ones `run` sets, once, for a binary's `main` (`obs-library-facade`).

## Invariants
- One `current_thread` runtime per daemon, dropped in sync code after `block_on` (ADR-157 item 4, ADR-206).
- A daemon's long-lived tasks (readers, the server, retrying clients) go on the daemon's own supervisor and run until
  the stop: an end before it, an error or a panic is the daemon's failure, a `TaskEnd` with the task's name and a
  `kind()`, the first stays reported to every later ask and in the drain's report (`Drained::SeenBefore`), and the
  daemon exits with a failure. A task's error has a kind (`spawn` takes an `E: HasKind`; a task that cannot fail
  returns `Result<(), !>`, skein-common's `NoKind`), and a failed task's end keeps it as its `TaskCause`, which
  the logs carry (`cause=bus-gone`, `F_CAUSE`; #953). No metric counts task ends: an end is fatal, so `/metrics` stops
  with the daemon and a counter would restart at zero before any scrape saw it. A task's name is lowercase words
  joined by `-`, checked at compile time in a constant. Release builds unwind, so a panic in a task is its end
  (ADR-206). A `Task` is for a job its owner waits for (a driver reload, ADR-192 item 3; a recorder, S3.02f).
- Whether a task ended before the stop is told as it returns, inside the task, not when its end is read: an end read
  only in the drain, after the stop, is still the failure it was (#1005).
- Only the main loop pings the watchdog, every half of the unit's `WatchdogSec=` and before each command, and only
  with `Healthy`, the proof every task runs, which only `Supervisor::healthy` makes (ADR-192 item 1). Only the daemon
  makes its supervisor, and only `run` makes an `SdNotify`: no other task can ping. A `WATCHDOG=1` that cannot be
  sent is logged at warn level and is `Pinged::Unsent`, never the daemon's failure (owner decision of 2027-01-01,
  #840; it refines ADR-206 item 1): a transient failure costs one of the two pings per `WatchdogSec=`, not a restart,
  and a socket that stays broken is left to systemd's watchdog, which restarts the daemon at `WatchdogSec=` as an
  exit would. A task's end stays fatal.
- A `Task` keeps its end once seen, so a wait dropped before it loses nothing (#374); it is `#[must_use]`, as
  dropping it requests its work's stop at once.
- `Daemon::ready` says what it did (`Readied`): `READY=1` sent, or nothing once the stop is requested.
- At SIGTERM or SIGINT the daemon sends `STOPPING=1`, requests the stop and drains every task, however long its
  cleanup takes: the unit's `TimeoutStopSec` bounds it, no constant here (ADR-206). The exit status is a success only
  for that stop with a clean drain.
- Every error implements `skein_common::error::HasKind`, whose `Kind` is a `skein_common::error::Kind` (ADR-216):
  the error's strum `EnumDiscriminants` where it has variants, `kind()` its generated `From`
  (`self.into()`); a kind keyed by something else (`NotifyErrorKind`, by the notice) an exhaustive match. `run`'s own
  errors are `RunError` (`RunErrorKind`: runtime, signals); what it logs that is no error value (panic,
  main-returned) is `RunFailure`.
- Both ends read at most `BODY_LIMIT`, 2 MiB, one constant (ADR-215), and name the built-in routes by the
  same `ApiPath` constants (`STATUS`, `METRICS`, `EVENTS`), checked at compile time; a daemon names its own routes by
  `ApiPath` constants too, which its clients share.
- The server (`Api` → `Listening` → `serve`) binds only a `SocketPath` (absolute, a socket address), replaces a stale
  socket file (one nobody listens on) and never deletes a file that is no socket or a socket someone listens on (a
  full listen queue counts as listened on). Its access is a `SocketMode` (read and write bits only) and a `Gid`, the
  group set before the mode. Every `/events` stream ends at the stop or an abort, so axum's graceful shutdown drains
  every connection and no task is left either way (ADR-157 item 4, ADR-206 item 5).
- The client opens a connection (`Client::open`, no request sent) and exchanges one request on it (`Opened::exchange`,
  consumed): the split the retries need (ADR-184 item 4, ADR-207). It drives the connection in the same task, joined
  with the exchange, never raced (a race loses the reply), so it spawns no task; each exchange at most
  `REQUEST_TIMEOUT`, 10 s. A conditional POST (`Request::PostConditional`) carries skein-http's `Precondition`:
  `If-Match` with a strong tag or `If-None-Match: *`. A reply of 2xx is a success whatever its headers: its `ETag` is
  parsed when asked (`Reply::etag`, skein-http's `StrongETag::from_reply`). A `Body` is opaque (`EMPTY`,
  `json`, `toml`) and never prints its bytes. Each error has its own kind enum (`OpenErrorKind`,
  `ExchangeErrorKind`); `AttemptErrorKind` is both, flat, built by `From`.
- Retries follow one pure table per phase, with ADR-184 item 4's backoff (1 s × 1.6 up to 15 s, exact `Duration`s,
  no jitter). Opening (`Retry::after_open`): a missing socket or a refused connection (`ENOENT`, `ECONNREFUSED`) is
  opened again for any request, a full listen queue for GET, PUT and a POST with a precondition only (ADR-207).
  Exchanging (`Retry::after_exchange`, those three only): a 503, a connection closed before the reply or a timeout is
  sent again; nothing else. A plain POST (`Request::Post`) is only opened again and exchanged once. `send_retrying`
  waits for a peer as long as it is down: a supervised task runs it, selected against its stop, never the loop that
  pings the watchdog (ADR-175 item 5).
- Logs: INFO for every target, a floor `RUST_LOG`'s directives add to (ADR-218, ADR-229, tracing-subscriber's
  `EnvFilter`): a unit's `Environment=RUST_LOG=…` drop-in changes one daemon's level without a rebuild.
  `skein_radiod=debug` raises radiod and keeps the rest at INFO, `warn` alone replaces the floor, `skein_radiod=off`
  silences that target only. In the journal an event's own fields carry the prefix `F_`, set
  explicitly (`F_KIND`, `F_ERROR`): `journalctl -u skein-radiod F_KIND=task-panicked -o json` (or `--all`: a
  multi-line field, a backtrace or an error chain, shows as a blob otherwise). A panic is one event, `F_KIND=panic`,
  with `F_PAYLOAD`, `F_LOCATION` (the panic's own; the event's `CODE_FILE` is the hook's), `F_THREAD` and
  `F_THREAD_ID`, and the fixed message "a panic". The thread is `main` for every supervised task (one
  `current_thread` runtime, ADR-206): a task's panic names its task by its span, `SPAN_NAME=task` with `F_NAME`.
  `F_BACKTRACE` is there only with `RUST_BACKTRACE` set (a drop-in as for `RUST_LOG`); a release build has no line
  tables, so it names the functions only (line tables would be an ADR).
- Metrics: every name a `MetricName` (checked at compile time, registered once) prefixed `skein_<service>_`, every
  series labelled `kind` with an outcome's or an error's kind enum, each at zero from the start (ADR-206 item 6).
