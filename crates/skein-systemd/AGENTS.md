# skein-systemd

systemd over D-Bus (ADR-097, ADR-186): a client that starts, stops and resets units and reads their state, waiting
for each job as `systemctl` does, on units named by a checked `UnitName`. skein-sim runs wmediumd and the nodes'
containers with it; radiod will run its `wpa_supplicant@` units with it (S3.04).

- **Not here:** no netlink, rustls or plotters; no simulator crate and no testbed type: skein-sim's `Unit` and its
  machined calls stay in skein-sim. No port or trait of a consumer: skein-sim's `Units` and radiod's port are theirs,
  implemented in their crates for `Systemd`, with their fakes (ADR-175 item 6). No clock and no timer: a job ends
  with its `JobRemoved` signal, so the unit's own timeouts bound it.
- **Dependencies:** only those on its list in `nix/rust.nix` (`checks.crate-deps`): `zbus`, `futures`, `strum`,
  `thiserror`, `skein-common` (ADR-186).
- **Unit names:** a `UnitName` is a name systemd.unit(5) allows for a unit systemd loads, plain or a template's
  instance, never a template itself; it is checked once where it is made (`FromStr`, `TryFrom<String>`), and every
  method takes one.
- **Jobs:** the client subscribes to `JobRemoved` before it asks for a job and waits for that job's own signal; `done`
  is the only success. A job result or unit state this crate does not know is an error (`UnknownName`), never a guess.
