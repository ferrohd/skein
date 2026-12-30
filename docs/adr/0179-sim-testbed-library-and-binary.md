# ADR-179 skein-sim as a testbed library and a binary

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-114 items 2 and 3 and takes its rejected alternative "Three crates (model,
  testbed library, binary)"; amends ADR-126 item 6 (rind's wrapper); 07 §6.3
- **Issue / PR:** #640 (architecture review of 2026-12-30); S3.01d (decision), S3.02e (implementation)

## Decision
Owner decisions of 2026-12-30.
1. **`skein-sim-testbed`** (layer 3, library): today's skein-sim library: the testbed, the run's directory with its
   file formats (written and read, `output::files`), provenance and the file helpers.
2. **`skein-sim`** (layer 4, binary) keeps its name, its Nix package and its binary (VM tests, experiments,
   `nix run .#sim` and `node-rust-packages` unchanged) and holds:
   - the command line, signals and exit codes (`main.rs`);
   - the commands `run`, `assess`, `compare`, `check`, `clean` (today's use cases in `main.rs`), called by its tests
     as functions;
   - the report and the comparisons' output (Markdown, SVG with plotters; ADR-135, ADR-173).
   clap, anyhow and plotters are its dependencies only.
3. **Direction:** skein-sim → skein-sim-testbed → skein-sim-model → skein-common, with skein-netlink, skein-runtime
   and skein-api below the library (ADR-175 item 8).
4. **The library's `pub` items are what skein-sim and its tests use** (ADR-114 item 5 applied to it): `RunDir`,
   `Recorded`, `columns` and the file helpers the report needs join it; the fakes behind `test-util` where the
   binary's tests need them.
5. **skein-sim's integration tests are one test binary.**
6. **rind stays where the TLS sessions are** (amends ADR-126 item 6): `deny.toml` lets only skein-sim-testbed, which
   holds the TLS sessions, depend on `rind-rustls` and `rind-rcgen` (they wrapped skein-sim); `rind` itself stays
   under them alone, and no node crate can take it in.

## Why
- Owner decision after the review of 2026-12-30: a bounded context per crate and an API between the testbed and the
  commands that the compiler checks.
- The report and the comparisons are where recent work happened (#636, ADR-173): about 2.5k lines with tests in
  `output/report` and `output/comparison`, and `main.rs` at 671 lines (`a246555`). In a crate of about 4k lines an
  edit there rebuilds a small test unit instead of skein-sim's whole one (1.8–2.2 s, measured 2026-12-30), and
  plotters leaves the library.
- What it does not change: an edit inside the testbed still rebuilds the library's unit (about 33k lines once
  skein-netlink is out), and the simulator's VM tests still depend on the binary. S3.15a decides with the timings
  whether the pure airtime core becomes a crate too.

## Rejected alternatives
- **One crate** (ADR-114): the commands, the report and the comparisons stay in the ≈ 40k-line unit; ADR-114's reason
  (no second consumer of a testbed library) is outweighed by the context and the API.
- **The binary with `main.rs` and the commands only:** a smaller API change, but the report and comparisons, the
  active area, stay in the library's unit (owner decision 2026-12-30).
- **The testbed split by subsystem:** the session wires 21 modules, and the play and the recorders depend on each
  other (S3.02f breaks that first).
- **The report in the model:** its timestamps (jiff) and plots (plotters) are outside the model's list (ADR-114).

## Consequences
- ADR-114 marked **[Amended by ADR-179: items 2 and 3]** and ADR-126 **[Amended by ADR-179: item 6]**; 07 §6.3 rows for
  skein-sim-testbed and skein-sim; AGENTS.md repository map; `nix/rust.nix` (the library's layer; the binary's
  closure); `deny.toml` (item 6); `nix/fixtures.nix` paths of moved fixtures; REUSE globs if a path changes.
