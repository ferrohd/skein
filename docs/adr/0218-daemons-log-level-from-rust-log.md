# ADR-218 The daemons log at INFO unless `RUST_LOG` says otherwise **[Amended by ADR-229: item 2, `RUST_LOG`'s directives add to an INFO floor]**

- **Status:** Accepted
- **Date:** 2027-01-01
- **Amends / supersedes:** — (adds tracing-subscriber's `env-filter` feature; ADR-206 item 3's logging)
- **Issue / PR:** #44 (S3.01), the simulator

## Decision
Owner decision of 2027-01-01.
1. **INFO by default:** every daemon and skein-sim log at INFO and above.
2. **`RUST_LOG` sets another level,** read through tracing-subscriber's `EnvFilter` (feature `env-filter`), with INFO as
   its default directive. It applies to journald and to the stderr fallback alike.
3. **Per unit, without a rebuild:** an `Environment=RUST_LOG=…` drop-in (`systemctl edit --runtime <unit>`, then a
   restart) changes one daemon's level on a running image. The simulator reads the same variable.

## Why
- Debugging on the bench and in the simulator needs more than INFO, and the image is read-only, so a rebuild per
  level is not an option. `RUST_LOG` is the variable the tracing ecosystem already reads
  (`EnvFilter::DEFAULT_ENV`, tracing-subscriber 0.3.24 `src/filter/env/mod.rs:249`).
- ADR-081: `env-filter` is a feature of a crate the workspace already uses. It adds one package, `matchers` 0.2.0
  (MIT, 727 M downloads); `regex-automata`, `regex-syntax`, `once_cell` and `thread_local` are in `Cargo.lock`
  already, and `cargo deny check bans licenses` stays green (a scratch workspace on main, 2027-01-01).

## Rejected alternatives
- **A `skein.settings` key per service:** a rebuild or a `node.toml` change for a debugging knob, and a key to keep
  in 07 §9.
- **INFO fixed, as today** (`crates/skein-runtime/src/log.rs:30`, `crates/skein-sim/src/main.rs:589`): no more detail
  without a rebuild.

## Consequences
- skein-runtime's logging and skein-sim's subscriber take `EnvFilter` with INFO as the default; `env-filter` on
  `tracing-subscriber` in both manifests.
- 07 §6.2.
