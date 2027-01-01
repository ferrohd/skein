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
