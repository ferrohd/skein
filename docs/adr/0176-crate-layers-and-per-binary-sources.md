# ADR-176 Crate layers checked, and each binary built from its own crates **[Amended by ADR-188: items 1–3, no layers; lists for the pure crates and the daemon cores]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-075 item 4 and ADR-114 item 4 (which crates have a dependency list); the binaries'
  source of S0.17 (`nix/rust.nix`)
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.01c (decision), S3.01e (implementation)

## Decision
Owner decisions of 2026-12-30.
1. **Every crate has a layer** in `nix/rust.nix`:

   | Layer | Crates |
   |---|---|
   | 0 vocabulary | skein-common, skein-proto |
   | 1 pure libraries | skein-sim-model, skein-api, `skein-*-core` |
   | 2 adapters, plumbing, harness | skein-netlink, skein-wpa, skein-runtime, skein-dst |
   | 3 shell libraries | skein-sim-testbed |
   | 4 executables | the daemons, skeinctl, skein-dashboard, skein-sim, skein-bench, skein-static-mesh |

2. **`checks.crate-layers`** fails when a path dependency (normal, build or dev) does not point to a lower layer, or a
   crate has no layer. A crate's dev-dependency on itself with `test-util` is allowed.
3. **Dependency lists** (`checks.crate-deps`) for every crate of layers 0–2; a new crate there joins with its list.
4. **Each binary package is built from its own crates:** the root `Cargo.toml` and `Cargo.lock`, the full source of the
   crates its normal and build path dependencies reach, and every other member's `Cargo.toml` with empty targets, so
   `cargo build --locked -p NAME` resolves the same lock file. The dependency builds and the workspace-wide checks
   keep the whole source.
5. **Test-only files the binaries never read:** `testOnlyDirs` gains `fakes`; `testOnlyFiles` gains `fake_net.rs`,
   `recorded.rs` and `test_support.rs`. New test-only files use these names, and new unit tests go in `tests.rs`
   files (AGENTS.md).
6. **`test-util` only from `[dev-dependencies]`:** a feature that turns on test helpers is never enabled by a normal
   dependency (checked with the manifests).

## Why
- Measured (2026-12-30): every binary's source is all of `crates/` (`nix/rust.nix:117-128`), so any production edit
  in any crate rebuilds 29 derivations, the `sim-node` system and all 10 simulator VM tests among them. With item 4:
  22 for a simulator edit, 25 for skein-static-mesh, 12 for skeinctl, 8 for skein-proto. Replayed over the last 122
  commits: binary builds 363 → 208, sim-node rebuilds 121 → 46.
- The daemons are the real gain: without item 4, every skein-sim commit (88 of the last 122) would rebuild every
  daemon, every node image and every node VM test.
- Tested 2026-12-30: with the other members missing, `--locked` fails ("cannot update the lock file"); with their
  manifests and empty targets it builds and the lock file is unchanged.
- 2,056 lines of fakes and recorded data escaped the filter: an edit to a fake rebuilt 29 derivations instead of 8.
- The lists check only three crates' direct dependencies today; with about 25 crates, a dependency on an executable
  crate or an upward one would pull a daemon's stack into another unseen. The check costs one evaluation (ADR-075's
  reason).

## Rejected alternatives
- **Per-crate derivations** (crate2nix): a skein-sim-only release build 12.2 → 10.5 s (−14 %), no nextest support,
  clippy and Cargo's own lints differ from cargo's, import from derivation.
- **Dropping `--locked`** (crane's workspace template): a package build could silently resolve another lock file.
- **A workspace-hack crate** (cargo-hakari): every binary gets the union of all features, hiding the missing features
  that per-binary `-p` builds catch; Zed removed theirs for spurious rebuilds.
- **cargo-deny `wrappers`** for the direction: fits one crate behind one wrapper (zbus), not layers.

## Consequences
- `nix/rust.nix` (layers, closures, filters, the manifest check); AGENTS.md (Conventions: layers, test-only names);
  ADR-075 and ADR-114 marked.
- Each crate extraction changes the manifests and the lock file, which reruns the shared dependency build once.
- Optional, vetted in S3.01e: `cargo hack check --workspace` (each crate on its own features).
