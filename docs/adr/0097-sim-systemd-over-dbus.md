# ADR-097 skein-sim controls systemd over D-Bus, with zbus and its own proxy **[Amended by ADR-108: item 3, `KillMachine` and `ResetFailedUnit`; ADR-186: the proxy and the job wait move to `skein-systemd`, shared with radiod]**

- **Status:** Accepted
- **Date:** 2026-12-20
- **Amends / supersedes:** — (07 §6.2: `zbus` joins the stack for skein-sim)
- **Issue / PR:** #219 (S2.02b)

## Decision
Owner decisions while planning S2.02b.
1. **skein-sim controls systemd units over D-Bus,** through `org.freedesktop.systemd1` on the system bus. It starts
   and stops wmediumd (S2.02b) and the node containers `container@skein-<N>` (S2.02c), and S2.09's crash and reboot
   events build on it.
2. **zbus** (6.8, tokio feature, the `proxy` feature only) is the D-Bus implementation. ADR-081 item 4 requires an
   ADR for a protocol crate.
3. **Its own proxy** (`#[zbus::proxy]`) declares exactly what skein-sim uses:
   - the Manager's `Subscribe`, `LoadUnit`, `StartUnit` and `StopUnit`, and its `JobRemoved` signal;
   - the `ActiveState` of `org.freedesktop.systemd1.Unit` and the `Result` of `org.freedesktop.systemd1.Service`.

   Later tasks add what they use, such as `KillUnit` for S2.09.
4. **Jobs are waited for as `systemctl` waits for them.** skein-sim listens for `JobRemoved` before it asks for the
   job, then waits for its job's signal:
   - `done` is success;
   - any other result is an error naming the job, the unit, the result and the service's `Result` (`exit-code`,
     `signal`, …).

   Job mode `replace`, `systemctl`'s default.
5. **States are a closed enum:** `ActiveState`, with the states `org.freedesktop.systemd1(5)` lists. Its text form is
   derived with strum (ADR-094), and a state the enum does not know is an error (`UnknownName`), not a guess.

## Why
- **D-Bus:** systemd's API itself, with typed errors and job results, where a `systemctl` subprocess would give exit
  codes and text. A run waits for many jobs at once (S2.02c starts every container), and signals report each job.
- **zbus:** the pure-Rust D-Bus implementation that runs on tokio, maintained and widely used (about 143 M
  downloads); with tokio and serde already in the tree it adds 12 crates.
- **Own proxy rather than `zbus_systemd`:** a few declarations of our own instead of a generated client for all of
  systemd's interfaces. The names and signatures are checked against the real systemd by the VM tests that use them.

## Rejected alternatives
- **`systemctl` through tokio::process:** no new crate, but exit codes and text instead of job results and errors.
- **`zbus_systemd`:** generated proxies for every systemd interface; one more crate, and a surface we do not use.

## Consequences
- **Code:**
  - `skein_sim::testbed::systemd`: the proxy, `Systemd`, `ActiveState`, `SystemdError`;
  - `skein-common`'s `UnknownName::of` and `TextForm` become public, and `assert_text_forms` is behind a `test-util`
    feature, so another crate's enums follow ADR-094.
- **Tests:**
  - unit tests of the states and the errors;
  - the VM tests `sim-testbed` (wmediumd's start, stop, leftovers, death) and later S2.02c's containers.
- **Docs:** 07 §6.2 lists `zbus`.
