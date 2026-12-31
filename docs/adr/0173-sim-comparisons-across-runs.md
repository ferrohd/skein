# ADR-173 Comparisons across runs: runs paired by seed, Student's t on their log-ratios or differences, verdicts on the interval **[Amended by ADR-195: item 10, `sim-chain-k` replaces `sim-band-gain`; ADR-202: item 2, a run lasts as long as its variant's runs]**

- **Status:** Accepted
- **Date:** 2026-12-30
- **Amends / supersedes:** amends ADR-127 item 1 (comparisons across runs, which it left to an issue of their own), item
  8 (the exit status of `compare`) and ADR-135 item 3 (a plot per comparison); 08 §2.4, §2.6, §4; 04 §6.5
- **Issue / PR:** #385

## Decision
Owner decisions while planning #385.
1. **A comparison file beside the scenarios** names its variants and its comparisons:
   - `name`: as a scenario's (lowercase words joined by hyphens): it names the report's directory;
   - `[variants]`: each a name and the scenario file its runs ran (absolute, or within the comparison file's
     directory). A run is put in a variant by its scenario's name, which `run.toml` records; no two variants have one
     scenario, every variant's runs fit the first variant's (the same nodes, and flows of the same names and kinds in
     the same order: `assess --scenario`'s check, ADR-127 item 6), and every variant is compared;
   - `[[compare]]`: what an `[[assert]]` table selects (`metric`, `flow`, `sender`, `receiver`, `node`, `originator`,
     `event`, `band`, `category`, `start_s`, `duration_s`; ADR-127 item 2), checked against every variant it names;
     the `aggregation` of each run's samples (ADR-127 item 3, of the metric's samples); the `variant`; its
     `baselines`, at least one, none twice, not the variant; a `name` as an assert's (else `<metric>-<n>`); and
     `thresholds`, `"<statistic> <comparison> <number>"`, the statistic `ratio` or `difference`, the comparison `<`,
     `<=`, `>` or `>=` (an interval never equals a number), the number finite and, for a ratio, above 0. Without
     thresholds, its statistics are reported.

   `fast_repair` (S5) and linkd (S4) are settings of simhost's image, not of a scenario: their variants get a key
   matched against the run's provenance when they exist, its text then known.
2. **`skein-sim compare FILE RUN-DIR… [--out DIR]`** reads each run's directory, refuses a run that failed or has not
   ended, one whose scenario is no variant's, one that does not fit its variant's scenario at its size, and a second
   run of a variant with one seed. The report goes into `DIR`, by default
   `/var/lib/skein-sim/comparisons/<name>/<UTC time to the millisecond>/`, which must not hold anything.
3. **One value per run:** the aggregation of the run's samples of the comparison's metric in its window, as an
   assert's threshold takes it. Samples are never pooled across runs (a run is one observation: a seed fixes what
   skein-sim draws, not the kernel's timing, ADR-105, ADR-160). A run without samples gives the comparison no data.
4. **Pairs by seed:** a run of the variant and one of a baseline with one seed are a pair; `sim-rng-v1` draws each
   link's shadowing, each node's place and walk, and each flow's phases from the seed and its own key alone (ADR-101,
   ADR-104, ADR-121), so the variants of a seed share them (common random numbers). A run without a partner is listed
   and not judged.
5. **Two statistics per baseline:** the ratio of the variant's value to the baseline's and their difference.
   - **Student's t:** the mean of the pairs' log-ratios, or of their differences, and its interval, each end a
     one-sided 95 % bound (a two-sided 90 % interval, as non-inferiority is judged); the ratio's estimate and
     interval are back from the logarithms, so the geometric mean's.
   - **A pair that is not finite** (a value infinite, as a reroute that never recovered, or zero for a ratio) leaves
     no mean: the interval is then from the least of the pairs' own values to the greatest, and a pair whose value
     is undefined (∞/∞, 0/0, ∞ − ∞) leaves every verdict inconclusive.
   - **At least 3 pairs;** fewer give no data.
6. **Verdicts on the interval:** a threshold holds against a baseline if the whole interval keeps it (`pass`), fails if
   none of it does (`fail`), and is `inconclusive` otherwise; `no-data` without an estimate. A comparison holds if
   every threshold holds against every baseline: T2's dual band clears 1.5 times each single band, so the better
   one, with no correction for the several (an intersection–union test).
7. **The exit status** (amends ADR-127 item 8): 0 if every comparison held (or reports only), 1 if a threshold failed,
   was inconclusive or had no data, 2 if the command failed. Unproven is not held, as a threshold without samples
   fails (ADR-127 item 5): the remedy is more runs.
8. **The report** (`compare.csv`, `report.md`, `plots/<compare>.svg`):
   - `compare.csv`: a row for each threshold of each comparison against each baseline, then one for each statistic
     no threshold bounds (`reported`): `compare,metric,aggregation,variant,baseline,statistic,pairs,estimate,low,
     high,method,threshold,verdict,reason`, the numbers to full precision, `method` `t` or `every-pair`;
   - `report.md`: how many comparisons held; the variants; the runs, each with how many of its own asserts held
     (shown, never judged here); what they ran on, a fact that differs between runs marked; each row's verdict; then
     each comparison with its reasons, its pairs by seed and those without a partner;
   - a plot per comparison: each run's value by variant with each seed's runs joined, and each pair's statistic
     with the estimate, its interval and the thresholds' bounds;
   - stdout: a line per row, then how many comparisons held, where the files are.
9. **Code where ADR-114 puts it:** the file, the pairs, the statistics and the verdicts in `skein-sim-model`
   (`comparison`); reading the runs and writing the report in `skein-sim`. Student's t quantile is `statrs`'s
   (default features off: `approx`, `num-traits` and `thiserror` are built), on `skein-sim-model`'s list
   (`checks.crate-deps`).
10. **An experiment exercises it on real runs:** `sim-band-gain`, a small T2. Four nodes 50 m apart in line without
    shadowing, each link but a neighbour's cut on both bands from t = 0; a TCP bulk flow from node 1's EUD to node
    4's across three hops; dual band (`ground`) against `mesh24` alone (`uas`), each with seeds 1–3, the variants
    taking turns, one scenario text per seed. Its verdict on `ratio >= 1.5` of the median throughput is recorded, not
    asserted: the emulated throughput can be bound by simhost's CPU rather than the medium, and T2's report is
    S9.03's.

## Why
- **The plan has no rule for comparing runs** (08 §3 gives T2's 1.5× and T12's "beats stock", 04 §6.5 a baseline,
  nothing on runs, seeds or confidence); ADRs compared variants by eye so far, "three runs each, within `main`'s
  spread" (ADR-139, ADR-163).
- **A run is one observation:** a seed draws the same inputs, not the same run (boot times, OGM sequence numbers and
  the kernel's timing vary, ADR-105, ADR-160), so a single run per variant judges noise as signal: a point estimate
  at a true ratio of 1.5 passes half the time. The simulation literature asks for independent replications and
  confidence intervals (Pawlikowski, Jeong and Lee, IEEE Communications Magazine 2002; Kurkowski, Camp and
  Colagrosso, "MANET simulation studies: the incredibles", 2005) and for the seeds and runs to be stated (ns-3's
  manual, §3.1.11; Hoefler and Belli, SC15), which the report does.
- **Pairing is free here:** ns-3 warns that a variant can shift its random streams (§3.1.10); `sim-rng-v1` keys each
  draw by purpose, so two variants of one seed draw the same.
- **Log-ratios with Student's t** suit 3 to 10 runs: rank tests cannot reach 5 % with 3 runs a side (Mann–Whitney's
  least one-sided p is 0.05, Google Benchmark asks for 9 repetitions), and the percentile bootstrap is too narrow below
  about 30 (Hesterberg, The American Statistician 2015). The geometric-mean ratio and its 90 % interval are
  bioequivalence's (Schuirmann's two one-sided tests, 1987).
- **A three-way verdict on the interval** is criterion.rs's (improved, regressed, within noise, on its bootstrap
  interval) and Optimizely's (winning, losing, inconclusive); judging the point estimate is what hyperfine and pyperf
  print, without a verdict.
- **Runs made elsewhere:** `fast_repair` and linkd are simhost settings, and `mesh5` alone is no scenario's (ADR-077),
  so a comparison reads runs that other simhosts or images made, as criterion.rs reads a saved baseline.

## Rejected alternatives
- **Variants as labels on the command line** (`--variant dual=DIR,…`): flexible, but a run given the wrong label is
  never noticed; its scenario's name tells it.
- **`[[compare]]` in a scenario with variant overlays:** one file would run and compare, but `fast_repair`, linkd and
  `mesh5` alone cannot be overlays, and ADR-091 rejected parameters.
- **The point estimate alone** (a ratio of the variants' aggregations, one run each): simplest, and wrong half the time
  at the bound.
- **The sign rule alone** (pass if every pair clears the bound): distribution-free and copes with infinite values, but
  87.5 % at 3 pairs; it is kept for the pairs that are not finite.
- **Pooling the samples of a variant's runs** (one p95 over every run's events): treats samples of one run as
  independent, and pairs nothing.
- **The bootstrap and rank tests:** too narrow, or unable to reach 5 %, at these counts.
- **A new exit status for inconclusive:** departs from 0, 1 and 2; inconclusive proves nothing, as no data.

## Consequences
- **Code:** `skein-sim-model`'s `comparison` (the file, `Compare::judge`, the statistics and verdicts) and
  `Scenario::select` (an assert's selection, shared); `verdict::sampled`; `skein-sim compare`,
  `output::comparison`, `output::rebuilt`, `Recorded::judgeable` and `testbed::measured::read_for`; `statrs`.
- **Tests:** Student's t quantile against the tables; the estimates against values worked out apart (SciPy); every
  verdict's case, the pairs not finite, the pairing, no data, several baselines; property tests of the interval; the
  file's problems at their places; the report's rows, its Markdown (a snapshot) and its plot; `skein-sim compare` on
  hand-made run directories; the experiment `sim-band-gain`.
- **Docs:** 08 §2.4 (comparison files), §2.6 (their report and the exit status), §4 (the experiment); 04 §6.5 (the
  baseline in runs of its own, as 08 §2.1 says); ADR-127 and ADR-135 marked.
- **Follow-ups:** `skein-sim run --seed`, so one scenario file makes every seed's run (#634); a scenario that runs
  `mesh5` alone, T2's other single band (#635, S2.14).
