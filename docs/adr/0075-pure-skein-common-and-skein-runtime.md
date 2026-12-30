# ADR-075 Pure `skein-common`, daemon code in `skein-runtime` **[Amended by ADR-076, ADR-081; ADR-114: item 4, a list per crate; ADR-175: item 3, what dev tools may depend on; ADR-176: item 4, layers and a list for every crate of layers 0–2; ADR-178: item 1, skein-common's `radio` module; ADR-190: item 1, skein-common holds the shared types only]**

- **Status:** Accepted
- **Date:** 2026-12-18
- **Amends / supersedes:** — (amends 07 §6.3, 09 row 2.1, 12 S3.01)
- **Issue / PR:** owner request, no backlog task

## Decision
1. **`skein-common` is pure and synchronous:** regulatory profiles and checks, configuration schema, merge and
   validation, `chan-seq-v1`, identities and addressing, units, TX power formula, secret types. No dependency on an
   async runtime, HTTP, protobuf, netlink, GStreamer or systemd; `std` (including reading a file) is fine.
2. **New crate `skein-runtime`** holds the code every daemon shares, moved out of the `skein-common` row of 07 §6.3:
   task supervision and shutdown, main-loop health feeding the systemd watchdog (07 §8.1), the Unix-socket HTTP server
   (`/status`, `/metrics`, `/events`) and client with retry and backoff (07 §7), Prometheus registry helpers and the
   journald logging setup. It is created with its first user, S3.01; it may depend on `skein-common`.
3. **Dependency direction:** daemons, `skeinctl` and `skein-dashboard` → `skein-runtime` → `skein-common`; dev tools
   (e.g. `skein-sim`) → `skein-common`; `skein-proto` (prost types only) depends on no Skein crate, and
   prost types do not leave the module that receives them (AGENTS.md, parse at the boundary).
4. **Enforced:** `checks.crate-deps` (`nix/rust.nix`) fails when `skein-common` has a direct dependency
   (normal, build or target-specific) outside its allowlist, today `serde`, `serde_json`, `thiserror`. A task that
   needs another pure crate adds it to the list in the same PR, where review sees it.

## Why
- In a comparable workspace (a 188-crate Rust backend analysed before this decision), the shared "pure" crates pulled
  in database drivers through one convenience edge, and 17 of 27 port crates depended on the infrastructure crate:
  nothing checked the direction, so it eroded. The check here costs one evaluation.
- The pure code carries the risk:high parts (regulatory checks, T8 parity, TX power); keeping it free of runtime
  dependencies keeps it small, fast to test, and usable by the dev tools without tokio or axum.
- Daemon plumbing (signals, watchdog, sockets, metrics) is the same in about eight daemons; one crate avoids eight
  copies.

## Rejected alternatives
- **A `runtime` cargo feature inside `skein-common`:** features unify across a workspace build, so once any daemon
  enables it every crate built alongside gets tokio and axum, and the boundary is invisible in review.
- **Keeping the helpers in `skein-common`** (07 §6.3 as written): mixes the pure, regulatory code with runtime
  dependencies.
- **One crate per helper (ipc, metrics, watchdog):** more crates without a second consumer for any of them.

## Consequences
- 07 §6.3 (crate table), 09 row 2.1 and 12 S3.01 updated; `skein-common`'s description and module docs updated.
- S3.01 creates `skein-runtime` before the radiod skeleton uses it.
