# skein-sim-model

The simulator's model (08 §2, ADR-114): scenario files and the runs they describe, tracks, links, a run's records, its
asserts' verdicts, comparisons across runs, plots and `skein-sim check`'s printout. skein-sim reads it. The root
`AGENTS.md` applies; this file adds to it.

## What it never has
- No async runtime (tokio included), sockets, netlink, D-Bus, namespaces, threads, processes, environment reads or
  clock reads: a run's time is a `Duration` from its t = 0, passed in.
- File reads in three places only, each a file and what it names: `Scenario::load` (and the route files it names),
  `Comparisons::load` (and its variants' scenario files) and `ImageConfig::load`. It writes nothing: a run's
  directory and its files are skein-sim's, which reads the records and hands them in (`Measurements`).
- Only the dependencies on its list in `nix/rust.nix` (`checks.crate-deps`).

## Invariants
- **Parse at the boundary:** a scenario or comparison file becomes its checked types once, every problem at its line
  (`LoadError`, `ComparisonsLoadError`); downstream code takes those types, never TOML. A scenario's default run is
  made once, when it loads (`Scenario::default_run`).
- **Proofs:** `Fitting` (asserts that can judge a run: its own, or another scenario's that `fits` it, ADR-127) is what
  `judge` takes; `Comparable` (a run with its variant's nodes, flows and duration, ADR-202) is the only way to a
  comparison's value; `Estimate`'s variants are `#[non_exhaustive]`, so only a comparison's judgement builds one.
  Their fields stay private, pinned by `compile_fail` doc tests (E0451, E0639).
- **A metric's nature** (numbers or yes-or-no) is its kind's (`TrendKind`, `RateKind`), and only aggregations,
  thresholds and samples of that nature go with it (`Bounded`, `Taken`, `Judged`): no judgement holds samples of the
  other nature.
- **`sim-rng-v1`** (ADR-101 item 5, ADR-121): a draw depends only on the seed, its purpose and its parts, never on the
  size of the run or the order of draws. `random` is its one implementation, and the golden vectors of
  `tools/link-budget-reference` pin it, so the same seed draws the same run on every build.
- **Text forms and kinds:** every enum with a text form derives it with strum and round-trips in a test; an error that
  reaches logs or metrics has a `…Kind` enum (ADR-216), which skein-sim turns into its label with `.into()` until its
  own kinds are enums.
- **Tests:** other crates' tests build this crate's values with `testing` and take the example scenarios from
  `examples`, both behind `test-util`.
