# ADR-175 Daemons as a pure core and a thin shell **[Amended by ADR-198: items 7–8, skein-api converts from the cores' types and depends on them]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-075 item 3 (dependency direction); AGENTS.md "Rust" (*External systems behind
  ports*, *Time is a parameter*); 07 §6.3
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.01c

## Decision
Owner decisions of 2026-12-30.
1. **A daemon with decision logic is two crates:** `skein-<name>-core` (library: its decisions) and `skein-<name>d`
   (binary: its shell). radiod (`skein-radio-core`, S3.01j), gossipd (`skein-gossip-core`, S4.01a) and linkd
   (`skein-link-core`, S4.07b) from their first task; pttd, videod and cotd are decided with A1–A3; eudd and the
   dashboard stay one crate while their logic is plumbing.
2. **A core is pure and synchronous,** as `skein-common` (ADR-075 item 1): no async runtime, sockets, files, threads or
   clock. Time comes only as an argument (`now: Instant`, or an elapsed `Duration`), randomness only from a seed it is
   given, and its outputs depend on its inputs alone: hash maps are allowed, but no iteration order of one reaches an
   output or a command (ordered collections where order matters). Its direct dependencies are on a list in
   `nix/rust.nix` (`checks.crate-deps`).
3. **Its API takes inputs and returns effects as data:**
   - `handle(&mut self, input: Input, now: Instant) -> Step`, with `#[must_use] Step { outcome, commands }`; the
     outcome carries its reason (AGENTS.md *Decisions return outcomes with reasons*) and a `kind()` label;
   - `next_deadline(&self) -> Option<Instant>`: when it wants `Input::Deadline`;
   - `status(&self) -> Status`: plain data for `/status`, never a secret.
   Lifecycles stay typestate inside the core. A command that needs a proof carries it: `Command::JoinMesh5(clearance)`,
   whose type only the state after CAC makes (05 §3.4).
4. **radiod's core is a level-triggered reconciler:** `plan(&Desired, &Observed, …, now) -> Plan` lists actions with
   their reasons; the shell runs them in order, stops at the first failure, observes again and verifies. What makes it
   observe and plan again is decided by S3.01i (ADR-183, reserved): 05 §5.2 names no trigger and no interval.
5. **A shell is thin:** one task owns the core and is its only writer; reader tasks turn I/O into inputs over bounded
   channels (a star, no channel cycles); `/status` is served from a `watch` snapshot and `/events` from a `broadcast`
   channel; the watchdog ping is sent from the same loop, so a stuck loop is restarted (07 §8.1). The shell reads
   tokio's clock, so `start_paused` tests hold; no other code reads a clock (root `clippy.toml`, S3.01f).
6. **Ports stay at the shell:** external systems sit behind narrow traits, one per consumer (AGENTS.md), defined in the
   shell crate that uses them and implemented there for an adapter crate's concrete client (`skein-netlink`,
   ADR-178). Adapter crates export clients, parsers and conversions into the `radio` vocabulary, not port traits.
   Fakes replay recorded transcripts, as today.
7. **Wire types meet the core in the shell:** `skein-api` (ADR-177) and `skein-proto` types are converted by functions
   in the shell. Gossip's packets are the exception: the core's wire module decodes and verifies them, as only the
   HMAC and replay check builds a verified packet (07 §7.5, T30).
8. **Dependency direction** (amends ADR-075 item 3): daemons, `skeinctl` and the dashboard → `skein-runtime`,
   `skein-api`, adapter crates and their own core → `skein-common`. Dev tools (`skein-sim`, `skein-sim-testbed`,
   `skein-bench`, in-process tests of several cores) may depend on `skein-runtime`, `skein-api`, adapter crates and
   cores. Nothing depends on an executable crate (ADR-176).

## Why
- The pure crates already work this way: skein-sim-model reads no clock, iterates only ordered maps and seeds every
  draw; skein-common has no ports; the testbed's adapters are pure parsers under thin I/O (review of 2026-12-30).
  The daemons need the rule before S3 writes the first one.
- Measured (2026-12-30, `1aacef2`, 32 cores): a crate's own test unit rebuilds in 0.6–0.7 s (skein-common), 0.9–1.0 s
  (skein-sim-model), 1.8–2.2 s (skein-sim); a pure crate skips the 70 runtime packages (34 s CPU cold). A core crate
  is a fast inner loop (`cargo nextest run -p`), a bounded context for one issue, and a boundary `checks.crate-deps`
  checks, which a module is not (ADR-114's reason for its own split).
- Prior art: sans-IO cores under I/O shells in quinn (`quinn-proto`), str0m, rustls' unbuffered API and Firezone's
  connlib (https://www.firezone.dev/blog/sans-io); level-triggered reconcilers in kube-rs
  (https://kube.rs/controllers/reconciler/) and nmstate (apply, verify, roll back); rust-analyzer's crates that
  "don't interact with the outside world" (https://rust-analyzer.github.io/book/contributing/architecture.html).
- In-process tests of several cores on virtual time (ADR-181) need cores as libraries without tokio.

## Rejected alternatives
- **Ports and adapters throughout** (service and repository traits injected into the logic, mocks): generic
  parameters and `Send` bounds through every layer, tests of mocks instead of decisions; Cargo and the dependency
  lists already keep dependencies pointing inward.
- **The core as a module of the daemon crate:** nothing checks its purity, its tests compile the daemon's runtime
  stack, and no other crate can depend on it.
- **An actor framework** (ractor, kameo, actix): systemd supervises the daemons, they talk over Unix-socket HTTP
  (ADR-014), and the scheduling of many tasks makes runs non-deterministic.
- **Async cores, or cores on turmoil or madsim:** a clock and a runtime inside the decisions; `--cfg` builds of the
  whole dependency graph.
- **One crate per layer of each daemon** (domain, application, infrastructure): more crates than checked boundaries.
- **A clippy ban on hash maps:** the rule that matters is that no iteration order reaches an output; owner decision
  2026-12-30.

## Consequences
- AGENTS.md "Rust": a rule *Daemons are a pure core and a thin shell*; *External systems behind ports* says where the
  traits live; *Time is a parameter* says that only a shell reads a clock (S3.01f adds the clippy check); each new
  crate has a short `AGENTS.md` (purpose, layer, what it must not depend on, invariants).
- 07 §6.3: rows for the core crates; the radiod, gossipd and linkd rows point at them. ADR-075 marked
  **[Amended by ADR-175: item 3]**.
- `nix/rust.nix`: a dependency list per core crate, added by the task that creates it.
- Backlog: S3.01c–S3.01m, S4.01a, S4.07b (12 §5).
