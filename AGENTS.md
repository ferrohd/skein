# AGENTS.md — instructions for AI coding agents (and humans)

Skein is an open-source MANET radio (dual-band Wi-Fi 6 mesh with 802.11s + batman-adv, NixOS, Rust).
Work is driven by GitHub Issues generated from `docs/plan/12-execution.md`. One issue = one pull request.

## Before you start an issue
1. Read this file, `docs/plan/README.md` and every document/ADR linked in the issue's **Context** section.
2. Check the issue's **Depends** issues are closed. If not, stop and say so.
3. Stay inside the issue's **Scope**; anything else goes into a follow-up issue (same milestone).
4. If the issue is larger than about one day of work, split it into new issues and implement only the first part.

## Hard rules
- **Never guess values** that are not in `docs/plan/` (channels, power, timers, ports, addresses, thresholds).
  If something is missing or contradictory: stop, label the issue `needs-decision`, and propose options.
- **Decisions are ADRs.** Never change an existing ADR in `docs/plan/02-decisions.md` silently; add a new ADR
  (`docs/adr/`, or the next ADR number in 02) that supersedes or amends it. A new crate needs an ADR only where
  ADR-081 item 4 says so (security, wire formats, runtime or framework, `risk:high`).
- **Regulatory limits and assertions** (`05-regulatory-profiles.md`, profile data, Nix assertions, TX power formula)
  are `risk:high`: change them only with an explicit owner decision referenced in the PR.
- **Kernel code** (batman-adv patch, kernel config) is `risk:high` and GPL-2.0-only.
- **Never weaken, skip or delete tests** to make CI pass. Fix the code or explain in the PR why the test is wrong.
- **No secrets in the Nix store** or in the repository (passphrases, keys). Secrets live in `/persist` at runtime.
  Keys recorded from a throwaway run, whose passphrase was random and is gone (e.g. `airtime/recorded.rs`), are test
  data, not secrets (#312).
- **No `unsafe` Rust** outside clearly marked FFI wrappers.
- Keep PRs small and focused; update docs in the same PR when behaviour changes.

## Repository map
| Path | Content |
|---|---|
| `docs/plan/` | The plan: scope/requirements (01), decisions/ADRs (02), architecture (03), networking (04), regulatory (05), hardware (06), software (07), simulation/testing (08), roadmap (09), risks/verification (10), glossary (11), execution backlog (12) |
| `docs/adr/` | New ADRs after bootstrap (one file each) |
| `flake.nix`, `nix/` | Nix flake (inputs; outputs as flake-parts modules in `nix/flake`), NixOS modules (`nix/modules/skein`), packages (`nix/pkgs`, all wired in its package scope `default.nix`; the crates' build in `nix/pkgs/rust`), repository checks (`nix/checks`), reports (`nix/reports`), eval tests (`nix/tests/eval`, `nix/tests/regulatory`), VM tests (`nix/tests/vm`, each file a check `vm-<file>`; helpers in `vm/lib`, experiments in `vm/experiments`) — from S0.04 (layout: ADR-221) |
| `crates/` | Rust workspace — from S0.06 |
| `hosts/` | NixOS configurations (sim-node, simhost, x86-bench, evk-*, carrier-reva) |
| `sim/` | Simulator scenarios and report summaries |
| `tools/` | Developer tooling (e.g. `tools/gh-backlog`) |
| `.agents/skills/` | Agent skills shared by all harnesses (`rust-skills`, vendored; see **Rust**) |

## Commands
Available as the corresponding bootstrap tasks land (S0.04–S0.07):
| Purpose | Command |
|---|---|
| Dev shell | `nix develop` |
| Format | `nix fmt` |
| All checks (CI equivalent: fmt, lint, unit, eval and VM tests) | `nix flake check` |
| CI's jobs; one job as `ci.yml` runs it (only what no binary cache holds) | `nix run .#ci -- jobs`; `nix run .#ci -- build <system> <job>` |
| Rust tests | `cargo nextest run` |
| Rust tests of one crate, the inner loop: after an edit it rebuilds only the crate's own test unit, in 0.5 s (skein-common), 1.3 s (skein-sim-model) or 2.1 s (skein-sim), against 2.6–2.8 s for the workspace's after an edit in skein-common or skein-sim-model (measured 2026-12-30, 32 threads) | `cargo nextest run -p <crate>` |
| Rust lint (as CI: rustc, clippy and Cargo lints) | `CARGO_BUILD_WARNINGS=deny cargo clippy --workspace --all-targets` |
| Rust doc tests (nextest skips them); with their error codes compared, as `checks.cargo-doctest-codes` | `cargo test --doc --workspace`; `RUSTDOC=rustdoc-codes cargo test --doc --workspace` |
| Rust docs (as CI: every intra-doc link resolves) | `CARGO_BUILD_WARNINGS=deny cargo doc --workspace --no-deps --document-private-items` |
| Licence check | `reuse lint` |
| Bump Rust (ADR-074) | `nix flake update rust-overlay`, then `nix flake check` (set `rust-version` if it fails; if `checks.public-api-foreign` reports a new rustdoc JSON format, check its walk against rustdoc-types' changelog, see that its fixture's report is unchanged, and add the version to `FORMAT_VERSIONS`) |
| Simulator (from S2) | `nix run .#sim -- <scenario>` |

Run `nix flake check` (or at least the checks relevant to your change) before pushing.

## Test levels
Unit (`cargo nextest`) · in-process tests of several daemon cores on virtual time, and recorded traces replayed into one
core (ADR-181) · NixOS VM tests (3–5 nodes, `nix/tests/vm`) · simulator scenarios (`sim/scenarios`, nightly ~20 nodes,
50 nodes locally) · later: x86 RF bench, conducted bench, field. Networked behaviour needs a VM or sim test, not only
unit or in-process tests. Test IDs (T1…T34) are defined in `docs/plan/08-simulation-testing.md`.

## Conventions
- Rust: latest stable (ADR-074), edition 2024, `tokio`, `tracing`, `serde`/`toml`, `thiserror`/`anyhow`, `prost`,
  `axum` (the base stack, not a closed list: ADR-081); warnings are errors in CI; see **Rust** below.
- Nix: `nixfmt`, `deadnix` and `statix` clean (`nix fmt` applies their fixes); options under `skein.*`, node settings
  under `skein.settings` with the `defaults.toml`/`node.toml` key names (ADR-085); profile data is read-only, defined
  once in `profiles.nix` (ADR-085); Nix assertions are the only check of it (ADR-076); rules that apply to node
  settings too (e.g. A6) are the same in Nix and in `skein-config`. An option declared before its implementation is a
  row of `nix/lib/pending.nix` (it warns when set); the implementing task removes the row (ADR-085).
- Python (scripts of the Nix checks and NixOS VM tests): in `.py` files, never inline in Nix strings, so `ruff`
  (`ruff.toml`) checks and formats them. A VM test script gets its Nix values as the dict `params`
  (`nix/tests/vm/lib/script.nix`); the test driver also lints and type-checks it. A VM test reads a guest file that can
  grow (a CSV, a log, a capture) or a long command output with `nix/tests/vm/lib/guest_files.py` (through the shared
  directory, checked by SHA-256), never from `succeed`'s output, which QEMU's virtconsole can cut short without an
  error; a value of one line stays on `succeed` (ADR-166, until the test driver stops losing output: #617).
- Commits: Conventional Commits, DCO sign-off (`git commit -s`), reference the task ID (e.g. `S1.04`) in the body.
- Licensing: REUSE. New source files carry SPDX headers
  (`SPDX-FileCopyrightText: 2026 Alessandro Ferrara` + `SPDX-License-Identifier: AGPL-3.0-or-later`;
  kernel/DT code `GPL-2.0-only`; docs `CC-BY-SA-4.0` via `REUSE.toml`). Add a licence text to `LICENSES/` with the
  first file that uses it (`reuse download <SPDX-ID>`).
- PR description: what/why, linked issue (`Closes #N`), how it was tested, new dependencies (ADR-081), docs touched,
  risk notes.

## Rust
- **Load the `rust-skills` skill before writing, reviewing or refactoring Rust** (`*.rs`, `Cargo.toml`, `build.rs`).
  It lives in [`.agents/skills/rust-skills/`](.agents/skills/rust-skills/SKILL.md); if your harness does not list it,
  read `SKILL.md` directly. Follow its *How to use*: open the rule files for every category the task touches. Cite rule
  ids (e.g. `type-no-stringly`) in reviews and when you deviate from a rule.
- The Skein rules below take precedence where they differ from the skill.

**Make invalid states unrepresentable.** Domain types, not primitives, cross function boundaries:
- **Parse at the boundary** (`api-parse-dont-validate`, `serde-try-from-validate`, `conv-tryfrom-fallible`): `node.toml`
  (07 §9), protobuf messages (`skein-proto`), the daemons' API bodies (`skein-api`, ADR-177), netlink, wpa_supplicant
  control messages and CLI input are converted into domain types once, where they enter. serde and prost types never
  reach domain logic (proto3 makes every field optional).
- **Newtypes with private fields and fallible constructors** (`type-newtype-validated`): e.g. `NodeId` holds 1–254
  only (04 §9); MACs, mesh IDs, addresses (`std::net`). Units are distinct types with only the arithmetic that makes
  physical sense (dBm, dBi, dB in the TX power formula, 05 §2.3). Times are `Duration`/`Instant`, never bare integers.
  A newtype is written out with std: an integer within a range has a private `NonZero` field where the range excludes 0
  (`num-nonzero`), an associated `RANGE` as the one source of its bounds, a `const fn new` and `TryFrom` with
  `serde(try_from)` (`NodeId`); in `skein-sim-model`, a name of lowercase words is a `String` newtype checked by a byte
  limit and `skein_common::name::is_word_list` (`ScenarioName`), a simulator quantity a finite `f64` newtype (`units`).
- **Closed sets are enums, alternatives are enums with data** (`type-enum-states`): `Mounting { Ground, Uas }`; a
  `mesh5` pair is a proof that it is one of the pairs the profile allows (05 §3.2), not an enum, as profiles are data
  (ADR-076, #312); a type like
  `enum RadioPlan { Mesh24Only, Dual { pair } }` makes `uas` + `mesh5` impossible instead of checking for it. No `bool`
  flags or `Option` fields whose valid combinations depend on each other.
- **Lifecycles are states** (`api-typestate`): e.g. `mesh5` transmits only after CAC (05 §3.4), so the transmit
  operation exists only on the state reached after CAC.
- **Proof types for checks that must not be skipped**: only the runtime validator builds a validated node configuration
  (node settings, 05 §4; profile data is trusted because Nix checked it at build time, ADR-076); only the HMAC and
  replay check builds a verified gossip packet (07 §7.5, T30). Downstream code takes the proof type, never the raw one.
- **No `Default` the plan does not define**: e.g. the mounting is required and has no default (05 §2.2).
- **Secrets** (mesh passphrase, keys) get a type without `Display`/`Serialize` and with a redacted `Debug`
  (`obs-no-sensitive-data`), wiped on drop with `zeroize` and not `Clone`: shared by reference or `Arc`; buffers
  that hold one are `Zeroizing` and sized before they are filled, so they never grow (ADR-115). The passphrase's
  crate, `skein-passphrase`, reaches only the binaries `nix/pkgs/rust/passphrase-binaries.nix` lists
  (`checks.passphrase-binaries`, ADR-190 item 9, ADR-198 item 5).
- **Exhaustive matches** on our own enums (`pat-exhaustive-enum`): no `_` arm, so a new variant fails to compile
  wherever it must be handled. No `#[non_exhaustive]` on an enum our own crates match, which would force a `_` arm
  outside its crate: exhaustive matches win. It may stay on a variant or a struct, where it only blocks construction
  from outside the crate.
- **Constants** come from `docs/plan` as named `const`s whose doc comment cites the section (see *Never guess values*). A
  number from a C header of a pinned source (kernel, batman-adv, wmediumd) is a one-line `const` whose doc comment
  starts with its C name, optionally followed by the header (``/// `IFNAMSIZ` (`include/uapi/linux/if.h`): …``); a
  struct's size or a member's offset is a `usize` whose doc comment starts with its C expression instead,
  `` `sizeof(struct NAME)` `` or `` `offsetof(struct NAME, member.member)` ``, a typedef's NAME without `struct` (as in
  C). Its value is literals and the file's other one-line integer constants (`1 + REQUEST_LEN + 1`).
  `checks.header-numbers` asserts it against the one header of `nix/checks/header-numbers.nix` that defines it. A
  `const`'s doc comment that starts with any other backticked ALL_CAPS name, or with `sizeof` or `offsetof` in any
  other form (a sum, a member of a `sizeof`), fails the check.
  A generic netlink family's command or attribute type is typed by its family, its number the argument of its `new`
  (`const BATADV_CMD_GET_ORIGINATORS: Command<Batadv> = Command::new(8);`), which the check reads as it reads an
  integer constant's value; a message of one family then takes no other's.

**Code conventions.**
- **Crates before own code** (ADR-081, ADR-048): `std`, then a crate the workspace already uses, then a new crate, then
  own code. A new crate first proves it is useful: it does exactly the job (the PR's tests run it against our own
  cases), it promises what we rely on (e.g. the same output across releases where nodes must agree, ADR-078), its types
  stay behind our boundary (a crate that lists the foreign types its API may name is held to its list by
  `checks.public-api-foreign`, `nix/checks/public-api-foreign/allowed.nix`), it is healthy (`cargo-deny`, maintained,
  known) and it costs less than the code we would own (`cargo tree`). Fill in the PR's *New dependencies* section; an
  ADR only where ADR-081 item 4 asks for one. Own code where a vetted crate would do needs a reason in the PR.
- **Dependencies** (`proj-workspace-deps`): every dependency of every crate, internal or external, is declared once in
  the root `Cargo.toml` `[workspace.dependencies]`, so the workspace has one version of each; a crate writes
  `name.workspace = true` (adding `features` if needed), never its own version. cargo-deny fails a dependency two crates
  declare without `workspace = true` (`deny.toml`, `[bans.workspace-dependencies]`) and a second version of a crate
  anywhere in the graph (`multiple-versions = "deny"`); a duplicate no update can merge yet is a `skip` there with its
  reason.
- **Crate dependencies** (ADR-188, ADR-190): the pure crates and the daemon cores (`skein-common`, `skein-settings`,
  `skein-profiles`, `skein-passphrase`, `skein-config`, `skein-proto`, `skein-sim-model`, `skein-api`, `skein-http`,
  each `skein-*-core`) have their dependency lists in `nix/pkgs/rust/allowed-deps.nix`
  (`checks.crate-deps`), so no async runtime, socket or I/O crate reaches them; a new one joins with its list. Each
  binary is built from the crates it compiles, so an edit rebuilds only the binaries that compile its crate
  (ADR-176). A crate is split off only for a reason its PR names: a second consumer, isolating code that can be pure,
  a measured bottleneck, a technical need (a proc macro, an FFI wrapper); never for tidiness alone.
- **A crate's own `AGENTS.md`** (ADR-175): every new crate has a short one beside its `Cargo.toml`: its purpose in one
  line, what it must not depend on, and its invariants, the absences first ("no tokio, no clock reads").
  It adds to this file and never contradicts it.
- **Lints** live in `[workspace.lints]` (`Cargo.toml`, incl. `clippy::pedantic`; clippy's `correctness` is an error
  even locally); the checks fail on any warning, including Cargo's own lints such as unused dependencies. Some rules
  here are lints too: `arithmetic_side_effects` and `as_conversions` (*Unit arithmetic is explicit*),
  `unwrap_used`/`expect_used` outside tests (`err-no-unwrap-prod`), `map_err_ignore` (*Errors*: keep the source),
  `unreachable_pub`. Override one item with `#[expect(lint, reason = "…")]` (`lint-expect-over-allow`): an invariant,
  a bounded count, an error with nothing to keep; `#[allow(…, reason = "…")]` only for generated code, whose lints
  vary with its input, under `#[expect(clippy::allow_attributes, reason = "…")]`.
- **Errors** (`err-thiserror-lib`, `err-source-chain`): `thiserror` enums; keep the source (`#[source]`/`#[from]`),
  never turn an error into a string inside another error; `anyhow` only in `main` and development tools. An error that
  reaches logs or metrics has a `…Kind` enum (`SettingsErrorKind`), an enum with a text form (below: strum's derives,
  `IntoStaticStr` and `VariantArray` among them, an explicit `to_string` per variant, a round-trip test with
  `assert_text_forms`), which its `kind()` returns. Where the kind is the error's strum `EnumDiscriminants`, `kind()`
  is strum's generated conversion (`self.into()`), exhaustive by construction with no second list to keep in step; a
  standalone `…Kind` enum (several variants share a kind, or the error is a struct) comes from an exhaustive `match`.
  No `_` arm either way. Logs and metrics take the enum, never a string, so every series starts at zero and no label
  can be misspelt; the text label comes from the enum.
- **Time is a parameter:** decision logic takes `now: Instant` (or an elapsed `Duration`) as an argument and never
  reads the clock; only the loop or adapter calls `Instant::now()`, tokio's (`tokio::time::Instant`), which paused
  tests control. A daemon's core reads no clock at all (ADR-175). Clippy checks it: the root `clippy.toml`'s
  `disallowed-methods` fail std's `Instant::now`, `Instant::elapsed`, `SystemTime::now` and `SystemTime::elapsed`,
  jiff's `Timestamp::now` and rustix's `clock_gettime` and `clock_gettime_dynamic`, so a clock read a shell needs (a
  run's start in UTC, wmediumd's `CLOCK_MONOTONIC`) says why in its
  `#[expect(clippy::disallowed_methods, reason = "…")]`; no crate adds a `clippy.toml` of its own, which would drop
  them. Timer behaviour is tested with `#[tokio::test(start_paused = true)]`, not real sleeps (`std::thread::sleep` is
  in `disallowed-methods` too).
- **Daemons are a pure core and a thin shell** (ADR-175): a daemon with decision logic (radiod, gossipd, linkd; later
  pttd, videod, cotd) is a library `skein-<name>-core` and a binary `skein-<name>d`. The core is synchronous and pure:
  no async runtime, sockets, files, threads or clock, its dependencies on a list in `nix/pkgs/rust/allowed-deps.nix`;
  no production file of a `skein-*-core` names std's `fs`, `net`, `thread`, `process`, `env` or `os` (addresses are
  `core::net`'s; kept by review, ADR-221). Its `handle(&mut self, input, now) -> Step` returns a `#[must_use]` outcome
  with its reason and the commands for the shell; `next_deadline()` says when it wants to run again, `status()` is plain
  data and never holds a secret. Its outputs depend on its inputs alone: hash maps are fine, but no iteration order of
  one reaches an output or a command. Clippy fails a hash map's or set's iteration methods (`disallowed-methods`) and a
  `for` loop over one (`iter_over_hash_type`) everywhere, so an iteration whose order reaches nothing says why in its
  `#[expect]`. A command that needs a proof carries it (`mesh5` joins only with the clearance the post-CAC state makes).
  The shell owns the I/O: one task owns the core and is its only writer, reader tasks send it inputs over bounded
  channels (no channel cycles), it runs the commands through its ports, serves `/status` from a `watch` snapshot and
  pings the watchdog from the same loop. radiod's core is a level-triggered reconciler: it plans from the whole desired
  and observed state, never from the event that woke it.
- **Decisions return outcomes with reasons:** control logic returns an enum per outcome carrying why (no `bool`, no
  `Option<()>`); status reason strings and metric labels come from it.
- **State machines:** an enum whose variants carry their state's data, a payload-free `Kind` with one
  `const fn may_advance_to(self, next: Self) -> bool` table, and tests over every pair (a refused transition leaves the
  state unchanged). Where an operation must not exist before a state is reached (`mesh5` before CAC), use typestate
  and pin the absence with a doc test that names the error code: ```` ```compile_fail,E0599 ````. Stable rustdoc does
  not compare the code; `checks.cargo-doctest-codes` does (#328), and so does `RUSTDOC=rustdoc-codes cargo test --doc
  --workspace` in the dev shell, which gives rustdoc alone `RUSTC_BOOTSTRAP=1`: on the whole build it reruns
  proc-macro2's build script, which then turns on an unstable feature, so every crate that uses a proc macro is rebuilt.
- **Unit arithmetic is explicit** (`num-overflow-explicit`): `checked_`/`saturating_` operations inside the unit types,
  so results never depend on the build profile's overflow checks.
- **Enums with a text form** (config, JSON, wire): one list of variants drives parsing and printing, with a round-trip
  test over every variant. strum derives it (ADR-094): `Display`, `EnumString`, `IntoStaticStr` and `VariantArray`, an
  explicit `#[strum(to_string = "…")]` on every variant, `UnknownName::of::<Self>` as the parse error; the test calls
  `assert_text_forms` with every text. The kind enum of an enum with data (`PurposeKind`) is its strum
  `EnumDiscriminants`: the same derives, parse error and enum doc in `#[strum_discriminants(…)]`, an explicit
  `#[strum_discriminants(strum(to_string = "…"))]` on every variant, whose doc strum copies to the kind's variant, so it
  describes the variant, not its data. An error's `kind()` returns its `…Kind` enum: strum's conversion from its
  discriminants, or an exhaustive `match` onto a standalone kind (*Errors*).
- **External systems behind ports:** netlink, wpa_supplicant, nftables, systemd and GStreamer sit behind narrow traits,
  one per consumer, with `impl Future<Output = …> + Send` methods, used through generics, not `dyn`
  (`async-fn-in-trait`, `trait-dyn-vs-generic`). The traits live in the shell crate that consumes them; an adapter
  crate (`skein-netlink`) exports concrete clients and conversions into domain types, not traits (ADR-175). Tests use
  hand-written fakes that record their calls and replay recorded transcripts (with a comment on where they were
  recorded); a method a fake must never see is `unimplemented!("not reachable from …")`. This deviates from
  `test-mockall-mocking`: the fakes double as transcript replayers. Fakes shared between crates sit behind a
  `test-util` feature (`test-utils-feature-gated`), which only dev-dependencies turn on (`checks.test-util-dev-only`).
- **Tests:** names are sentences (`a_radar_hit_blocks_the_pair`, `test-descriptive-names`); decision-vector tests are
  `#[rstest]` with one named `#[case::<what_it_is>(…)]` per case (the function's name is the sentence), each a test of
  its own, and `#[values]` for products; a loop only where the cases share state or are generated (`VARIANTS`,
  property tests). Property tests run with a fixed
  seed in `nix flake check` and a random one locally; commit `proptest-regressions/`. A crate's test constructors
  (`node_id`, `secs`, `static_node`, `Scenario::from_text`, …) live in a `testing` module: the crate's (feature
  `test-util`) or, where they need its private items, their type's module's (`cfg(test)`, or `test-util` when other
  crates' tests use them), `#[track_caller]` and `const` where they can be; tests use them and never write their own
  copy. Long rendered output (a report, a configuration file, a printout) is an `insta` snapshot, reviewed with `cargo
  insta review` and committed in `snapshots/`; short expectations stay inline. Test-only files have the names the binaries'
  Nix source leaves out (`testOnlyDirs`/`testOnlyFiles` in `nix/pkgs/rust/sources.nix`: `tests.rs`, `testing.rs`,
  `fixtures.rs`, `examples.rs`, `fake_net.rs`, `recorded.rs`, `test_support.rs`, `tests/`, `fakes/`, `examples/`,
  `snapshots/`, `proptest-regressions/`), so a change to them rebuilds no binary and no VM test, but for an example
  program in `examples/`, which rebuilds itself and the VM test that runs it (`rust.examples`); new unit tests go in a
  `tests.rs` file, not an inline `mod tests` block (ADR-176). A production file holds no test-gated item but the
  declarations of its test modules (`#[cfg(test)] mod tests;`,
  `#[cfg(any(test, feature = "test-util"))] pub mod testing;`): a test helper goes in its module's `testing.rs` or
  `tests.rs`, an impl there keeping its callers, a derive only tests use becomes an impl there, and no test function
  sits outside them (kept by review, ADR-221).
- **Comments** explain why, not what. A number in a comment cites its source (§, ADR, measurement and date); counts
  that go stale ("all 4 crates") stay out.

## Definition of done
Code formatted and linted · unit tests (+ VM/sim test for networked behaviour) · docs updated in the same PR · REUSE
compliant · CI green · reviewed and merged by the owner (squash merge into `main`).
