# skein-sim-model

The simulator's pure model (08 §2, ADR-114): scenario and comparison files parsed into runs, links, records, verdicts
and plots. The root `AGENTS.md` applies; this file adds to it.

## What it never has
- No async runtime (tokio included), sockets, netlink, D-Bus, namespaces, threads, processes, environment reads or
  clock reads: a run's time is a `Duration` from its t = 0, passed in.
- File reads in three places only, each a file and what it names: `Scenario::load` (and the route files it names),
  `Comparisons::load` (and its variants' scenario files) and `ImageConfig::load`. It writes nothing: a run's
  directory and its files are skein-sim's, which reads the records and hands them in (`Measurements`).
- No hash maps: ordered collections wherever an order can reach an output, so a run repeats for its seed.
- Only the dependencies on its list in `nix/rust.nix` (`checks.crate-deps`).

## Invariants
- **Parse at the boundary:** a scenario or comparison file becomes its checked types once, every problem at its line
  (`LoadError`, `ComparisonsLoadError`); downstream code takes those types, never TOML. A scenario's default run is
  made once, when it loads (`Scenario::default_run`).
- **Proofs:** `Fitting` (asserts that can judge a run: its own, or another scenario's that `fits` it, ADR-127) is what
  `judge` takes; `Comparable` (a run with its variant's nodes, flows and duration, ADR-202) is the only way to a
  comparison's value; `Estimate`'s variants are `#[non_exhaustive]`, so only a comparison's judgement builds one.
  `Fitting`'s and `Comparable`'s fields are private (E0451); `Estimate`'s variants cannot be built outside the crate
  (E0639), though their fields are public to read.
- **A metric's nature** (numbers or yes-or-no) is its kind's (`TrendKind`, `RateKind`), and only aggregations,
  thresholds and samples of that nature go with it (`Bounded`, `Taken`, `Judged`): no judgement holds samples of the
  other nature.
- **`sim-rng-v1`** (ADR-101 item 5, ADR-121): a draw depends only on the seed, its purpose and its parts, never on the
  size of the run or the order of draws. `random` is its one implementation, and the golden vectors of
  `tools/link-budget-reference` pin it, so the same seed draws the same run on every build.
- **Text forms and kinds:** an enum with a text form (a scenario key, a CSV column) derives it with strum and
  round-trips in a test (`assert_text_forms`). A text form that carries a value or joins others (e.g. `Aggregation`'s
  `p(N)`, `Percentile`, `Threshold`, `Bound`, `MetricKind`) writes `Display` and `FromStr` by hand, with a round-trip
  test; some labels are still written by hand until #890 derives them (e.g. `Verdict`'s, `CompareVerdict`'s,
  `Method`'s and the sessions' `outcome`). An error that reaches logs or metrics has a `…Kind` enum, its `HasKind::Kind` (ADR-216).
- **Tests:** other crates' tests build this crate's values with `testing` and take the example scenarios from
  `examples`, both behind `test-util`.
