# ADR-114 `skein-sim-model`: the simulator's pure model as a crate of its own **[Amended by ADR-176: item 4, layers and a list for every crate of layers 0–2; ADR-178: the Linux adapters, decided with S3.02; ADR-179: items 2 and 3, skein-sim as a testbed library and a binary; ADR-190: the rejected split of skein-common, decided]**

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-075 item 4 (`checks.crate-deps` per crate) and ADR-091's consequences (the
  crate); 07 §6.3
- **Issue / PR:** #299 (Rust review of 2026-12-24); code in #300, #301, #302, #303

## Decision
Owner decisions after the Rust review of 2026-12-24.
1. **A new library crate, `skein-sim-model`,** holds the simulator's model: the scenario files (format, parser,
   checks, ADR-091, ADR-092), the run they expand into, mobility (tracks, routes, random waypoint and placement,
   ADR-103, ADR-104), `sim-rng-v1` and the link budget (ADR-101), the links at a time of the run and the events'
   impairments (ADR-105, ADR-107). Today's modules `scenario`, `mobility`, `random` and `link` move into it.
   - **Pure and synchronous,** as `skein-common` (ADR-075 item 1): no async runtime, netlink, D-Bus, namespaces or
     run output; `std` reading a file (a scenario, a route) is fine. It builds on any OS.
   - **Its direct dependencies are on a list** in `nix/rust.nix`, today `skein-common`, `serde`, `thiserror`, `toml`,
     `strum`, `geojson` and `sha2`. A task that needs another pure crate adds it to the list in the same PR, with
     the ADR-081 vetting.
2. **`skein-sim` keeps its name, its Nix package and its binary:** the testbed on simhost (ADR-093 and after), the
   run's directory (`RunDir`, ADR-110, ADR-111) and `main.rs`. It depends on `skein-sim-model`. skein-bench's
   recorders write their own output (08 §6), so the run's directory stays here.
3. **Dependency direction:** `skein-sim` → `skein-sim-model` → `skein-common`; `skein-bench` (H8) →
   `skein-sim-model`. The model depends on no Skein crate but `skein-common`.
4. **`checks.crate-deps` checks a list per crate** (amends ADR-075 item 4): `skein-common`'s list unchanged,
   `skein-sim-model`'s, and `skein-proto`, which may depend on no Skein crate (ADR-075 item 3, now checked).
5. **The model's API is what leaves it:** what `skein-sim`, its tests and skein-bench use is `pub`, the rest
   `pub(crate)`. Helpers that only `skein-sim`'s tests need sit behind a `test-util` feature, as in `skein-common`.
6. **New simulator code goes where its dependencies allow:** code that needs neither the testbed nor the run's
   directory goes into the model. For S2.13, the `[[assert]]` table (part of the scenario format, ADR-092) is the
   model's; evaluating asserts and writing the report go to the model where they are functions of parsed data, to
   `skein-sim` where they read the run's directory.
7. **Order:** the shared test fixtures behind `skein-common`'s `test-util` (#300), the public items narrowed (#301)
   and the module cycles broken (#302), then the move (#303), each its own PR, before S2.13.

## Why
- **The boundary is there, unchecked.** None of `scenario`, `mobility`, `random` or `link` uses tokio, netlink,
  zbus, nix or rustix (checked 2026-12-24); only the testbed does, and only `main.rs` uses clap and
  tracing-subscriber. One `use` would pull the testbed's stack into the model unseen in review: ADR-075's reason for
  a pure `skein-common`.
- **A second consumer is planned:** skein-bench "reusing `skein-sim` scenarios" (07 §6.3), a "topology library
  shared with sim scenarios" (09 row 8.3), able to move earlier than H8 (12 §6). Against the whole of `skein-sim` it
  would link 113 packages, netlink and D-Bus included, to read a scenario; the model alone has about 40 (`cargo
  tree -e normal`, 2026-12-24).
- **S2.13 is the next model code.** Splitting before it avoids writing the assertions in `skein-sim` and moving them.
- **A real API.** In one crate the testbed has 346 `pub` items and about 11 leave it; the model has about 270 and
  about 40 leave. Behind `pub`, `unreachable_pub` and `dead_code` see none of the rest.
- **Not for build time** (measured 2026-12-24, 32 cores): a cold build of the workspace takes 13.1 s, the
  `skein-sim` library starting at about 7.1 s once `netlink-packet-route` (3.2 s), `zbus` (2.5 s), `tokio` and
  `wl-nl80211` are built; an edit rebuilds in 1.3–1.7 s wherever it is. Model-only tests skip the runtime crates on a
  cold build; incremental builds barely change.

## Rejected alternatives
- **One crate, module cycles broken only:** cheap, but nothing checks the boundary, skein-bench would link the
  testbed, and S2.13 would land in `skein-sim`.
- **A `testbed` cargo feature in `skein-sim`:** features unify across a workspace build, so the boundary is invisible
  (ADR-075's reason).
- **Three crates (model, testbed library, binary):** no second consumer for a testbed library; keeping `skein-sim`
  whole leaves the VM tests, `node-rust-packages`, `nix run .#sim` and the package unchanged.
- **`RunDir` in the model:** skein-bench writes its own output; the model stays free of run output (and `jiff`).
- **`skein-scenario` as the name:** the crate holds mobility, propagation and the links too. **`skein-sim-core`:**
  says less.
- **Waiting for skein-bench (H8),** as `skein-runtime` waits for its first user (ADR-075 item 2): S2.13 would move
  twice, and the boundary is unchecked meanwhile.
- **Splitting `skein-common` too** (a regulatory crate): its `risk:high` code spans `regulatory`, `tx_power`,
  `config`'s checks and `chan_seq`, so such a crate would take almost all of it, and no consumer needs a part of it.
- **The Linux adapters now** (generic netlink, nl80211, batman-adv, systemd): no second consumer before `skein-radiod`
  (S3.02, S3.07) or `skein-linkd` (S4.07); decided then.

## Consequences
- **Code** (#303): `crates/skein-sim-model` with the four modules, their tests, `proptest-regressions/scenario`, the
  fixtures `link-budget-v1`, `local-frame-v1` and `mobility-v1`, and `tests/scenarios/`; `tests/scenarios.rs`
  splits (loading and `check` tests move, the testbed's stay); the root `[workspace.dependencies]` entry.
- **Nix:** `nix/rust.nix` (`crate-deps` per crate); `nix/fixtures.nix` (the three paths); the reference tools'
  docstrings. The members glob, the source fileset, REUSE's globs, the packages, the VM tests and the apps are
  unchanged.
- **Docs:** 07 §6.3 (`skein-sim-model`, `skein-sim`, `skein-bench`); ADR-075 and ADR-091 marked.
