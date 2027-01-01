# skein-systemd

systemd over D-Bus (ADR-097, ADR-186): a client that starts, stops and resets units and reads their state, waiting
for each job's own signal, each command within its connection's bound (ADR-192, ADR-199), on units named by a checked
`UnitName`. skein-sim runs wmediumd and the nodes' containers with it; radiod will run its `wpa_supplicant@` units
with it (S3.04).

- **Not here:** no netlink, rustls or plotters; no simulator crate and no testbed type: skein-sim's `Unit` and its
  machined calls stay in skein-sim. No port or trait of a consumer: skein-sim's `Units` and radiod's port are theirs,
  implemented in their crates for `Systemd`, with their fakes (ADR-175 item 6). No clock read of its own: tokio's
  timer bounds a command (`tokio::time::timeout`), so paused-time tests drive it.
- **Dependencies:** only those on its list in `nix/pkgs/rust/allowed-deps.nix` (`checks.crate-deps`): `zbus`, `futures`,
  `strum`, `thiserror`, `skein-common` (ADR-186), and `tokio` with `time` for the bound (ADR-199).
- **Unit names:** a `UnitName` is a name systemd.unit(5) allows for a unit systemd loads, plain or a template's
  instance, never a template itself; it is checked once where it is made (`FromStr`, `TryFrom<String>`), and every
  method takes one.
- **Jobs:** the client subscribes to `JobRemoved` before it asks for a job and waits for that job's own signal; `done`
  is the only success. A job result or unit state this crate does not know is an error (`UnknownName`), never a guess.
- **Signals are read, never left waiting:** every stream of one match rule shares one zbus queue of 64 messages, and
  zbus's reader waits for room in it before it reads on (zbus 6.11.1, `Connection`), so unread signals hold back every
  reply on the connection. A job's stream is read from its subscription on, while its call is pending too, keeping the
  signals that come before the reply (#767), and dropped before a failure's explanation is asked for.
- **Callers keep reading too:** that holds only while each command's future is polled to its end or dropped. A caller
  never holds a command's future unpolled (a `select!` arm not taken, a `FuturesUnordered` it stopped driving) while
  it awaits another call on the same connection, and a consumer that opens a stream of its own on `connection()`
  keeps reading it or drops it (radiod's loop, S3.01m; skein-sim's lifecycle).
- **Bounds:** `Systemd::connect` takes a `Bound`. `Within(limit)`, a `Limit` longer than zero: each command, its job
  and its D-Bus calls together, at most the limit, and each D-Bus call of the connection at most the limit (zbus's
  method timeout). `AsSystemctl`: each D-Bus call at most sd-bus's default, 25 s (sd_bus_set_method_call_timeout(3)),
  and a job until the unit's own timeouts end it. **Only skein-sim passes `AsSystemctl`**; a daemon passes `Within`,
  below its watchdog's ping interval (ADR-192, ADR-199). A command out of time fails with `SystemdError::Timeout`
  (`command-timeout`), a D-Bus call's `TimedOut` included; a job systemd reported failed stays `job-failed`, explained
  only until the command's deadline. The client cancels no job, and a late `JobRemoved` reaches no later command,
  which waits for its own job's signal. `connect` itself is bounded only call by call.
- **radiod's bound:** `COMMAND_BOUND` is the one definition of radiod's command bound (ADR-192 item 2, ADR-208): its
  units' jobs, their D-Bus calls and its nl80211 requests end within it. It lives here, the crate that applies it as
  `Bound::Within(COMMAND_BOUND)`, which radiod depends on (ADR-186); the core runs no command, and skein-common keeps to
  shared types (ADR-190 item 1). `bound_from` computes it at build time by ADR-208 item 2's rule from
  `LONGEST_MEASURED_COMMAND`, the longest `wpa_supplicant@` command (the job and the client's reads after it, ADR-228)
  the `wpa-supplicant` VM test measured with the `unit-job` example (`examples/unit-job/`): twice it, rounded up to the
  next multiple of 100 ms, and the build fails unless that is below `WATCHDOG_PING_INTERVAL`. A new measurement changes
  `LONGEST_MEASURED_COMMAND` and its citation alone. `radios.nix`'s `TimeoutStopSec` and `JobTimeoutSec` stay above zero
  and at or below it: `nix/checks/rust-fixtures/fixtures.nix` copies them into `tests/fixtures/`, and a test compares.
- **A stop says how it ended:** a stop job ends `done` once the unit is down, also when systemd killed the service at
  its `TimeoutStopSec`. `stop` therefore reads the service's `Result` after the job, within the same bound, and returns
  a `#[must_use]` `Stopped`: `Clean` where systemd leaves the service dead (`success`, or a skip by `ExecCondition=`,
  `service_enter_dead` in systemd v262.2), `Unclean` with a `ServiceFailure` where it leaves it failed, or
  `NoServiceResult` for a unit that is no service. The service result is parsed once, into `ServiceResult`, which failed
  jobs' explanations carry too. The service is pinned for the read: `RefUnit` before the stop, awaited (a refused
  reference fails the stop), and `UnrefUnit` after the read, on a failed stop too (`pinned`), sent without waiting for a
  reply, its failure never replacing the stop's outcome; systemd unloads no unit a client references, so the result is
  the run's own. A stop that outlasts its bound is dropped with its reference held, which lasts until the client leaves
  the bus. With the `wpa_supplicant@` units' shipped timeouts, at most the bound, a stop systemd has to kill outlasts
  the bound: it ends as `command-timeout` or as `job-failed` with the job result `timeout`, whichever the client sees
  first, and radiod treats both alike: the kill shows on its next command, whose stop reads it (S3.04). An unclean
  stop is no error: the unit is down, and a failed unit keeps its result, so a later stop would fail again; the consumer
  decides (radiod logs and counts it, S3.04; skein-sim ignores it, and a result this systemd added too).
