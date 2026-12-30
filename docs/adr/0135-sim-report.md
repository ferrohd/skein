# ADR-135 The run's report: Markdown with each assert's plot over the run's time, and what the run ran on **[Amended by ADR-173: item 3, a plot per comparison across runs]**

- **Status:** Accepted
- **Date:** 2026-12-25
- **Amends / supersedes:** amends ADR-127 items 1 and 7 (S2.13b: the report, its plots and its provenance) and ADR-110
  item 8 (`run.toml` records what the run ran on); 08 §2.6, §4; 12 §5 (S2.13b)
- **Issue / PR:** #383 (S2.13b)

## Decision
Owner decisions while planning S2.13b.
1. **The report** goes into the run's `report/` (or `--out`) with `asserts.csv`, when `run` ends and on `assess`:
   - **`report.md`:** how many asserts held; the run (scenario, nodes, seed, duration, how it ended, its t = 0); what it
     ran on (item 4); each threshold's verdict; the events as played; then each assert with its verdicts' reasons, its
     samples' count and window, and its plot;
   - **`plots/<assert>.svg`:** the plot of each assert with samples (an assert's name is a file's, ADR-127 item 2).

   stdout names `report.md` after `asserts.csv`.
2. **Each sample has its time** in the run, the plots' time axis:
   - `delivered`, `delay_s`, `pdv_s`: when the datagram was sent; `gap_s`: when the silence started;
   - `reroute_s`, `route_switch_s`, `channel_move_s`: when their event started;
   - `throughput_mbps`, the airtime shares, `frames`, `airtime_pct`, `looped`: when their second started;
   - the session metrics: when the session started; `peers`, `on_channel`, `channel_mhz`: when the dump answered.

   `formation_s` (one per node) and `route_changes_per_min` (one per route) have no time of their own.
3. **The plots,** with plotters' SVG backend and its line series alone (ADR-127 item 1):
   - **A trend with times:** each sample over the run's time (the assert's window, widened to a sample outside it),
     up to 1000 samples each a point; more in 500 equal time buckets, each its smallest-to-largest band and its median
     (the nearest rank, as `med`), whose line breaks at buckets without samples: a silence is no ramp. An infinite
     sample is marked at the top edge.
   - **A rate:** its share of yes in each of 500 equal time buckets that holds samples.
   - **Numbers without a time:** their empirical distribution, the share of the samples at most each value; above 1000
     values, 500 steps at equally spaced nearest ranks. The infinite ones end the line below 1; its legend counts them.
   - **Bounds and events:** every threshold but `count`'s is a dashed line at its bound. On a time axis, every event of
     the run is a vertical line, bold those of the kind the assert follows (`reroute_s` and `route_switch_s` their
     `event`, `channel_move_s` the radars).
   - **Layout:** 1000 × 400 px, the legend beside the chart.

   The limits and sizes are presentation only, the owner's choice; no plan value bounds them.
4. **What the run ran on** is read when it starts, before the testbed is built, into `run.toml`, so `assess` reports it
   wherever it runs:
   - **`revision`:** `nixos-version --json`'s `configurationRevision`, which `nixosConfigurations.simhost` sets from
     the flake (`self.rev`, else `self.dirtyRev`); a VM test's system sets none, so its checks stay cached across
     commits. `nixos-version` is run from NixOS's system profile, `/run/current-system/sw/bin`, with it as its `PATH`
     (its script runs `cat`): a run's unit may have any `PATH`, and a transient one (`systemd-run`) has systemd's
     own, without it;
   - **`nixos`:** its `nixosVersion`;
   - **`kernel`:** `/proc/sys/kernel/osrelease`;
   - **`batman_adv`:** `/sys/module/batman_adv/version`;
   - **`fast_repair`:** `/sys/module/batman_adv/parameters/fast_repair`, batman-adv's module parameter, one for every
     node of the run (08 §2.1), not each node's as 12's S2.13b row first said; the module has none before S5.

   `[provenance.known]` holds each fact read, `[provenance.unknown]` why each other could not be; skein-sim's version
   was there already. A fact that cannot be read is logged as a warning and the run goes on. A `run.toml` without a
   provenance reports each fact as not recorded.
5. **`events.csv` is read for every report,** which lists and draws the events; before, only the metrics that follow
   events read it.

## Why
- **Samples over time with the events:** a reroute's gap is read against the cut that caused it. Load-test reports
  (k6, Grafana, Locust) plot a metric over time with its thresholds as lines.
- **Buckets:** a 1-h probe has 180 000 delays; as points, an SVG of megabytes that no one can read. A band from the
  smallest to the largest keeps every spike in sight, which a mean would hide.
- **Shares for a rate:** a yes or no per sample is unreadable as points; a bucket's share shows when deliveries failed.
- **The distribution of numbers without a time:** there is no time to plot them against, and it shows the percentiles
  that their thresholds bound.
- **Read at the start:** `assess` may run on another host, or after simhost is rebuilt; what that host runs says
  nothing about the run.
- **Unknown, with why:** a run without its revision still measures the network; its report says what is missing.
- **The legend beside the chart:** plotters' own legend is drawn over the data.
- **plotters:** checked again in December 2026 against newer crates. Its SVG backend with line series is four small
  crates (plotters, plotters-backend, plotters-svg, num-traits), the same criterion uses; its last release is from
  September 2024, and the SVG it writes is plain elements. charts-rs pulls serde_json, ttf-parser and arc-swap for
  its own fonts and themes; kuva, first released in 2026, pulls chrono and colorous; charming renders SVG through a
  JavaScript runtime; poloto lays out its own labels in CSS-styled SVG, with one maintainer and a three-year gap
  before its last release.

## Rejected alternatives
- **Only the distribution of every metric:** no view of when anything happened.
- **Every sample as a point:** see *Why*.
- **Provenance read when the report is written:** it would describe the host that assesses.
- **No run without full provenance:** see *Why*.
- **An SVG writer of our own:** axes, ticks and labels to own, which plotters lays out.
- **Each node's `fast_repair`:** the nodes share simhost's kernel and its one module (08 §2.1).

## Consequences
- **Code:**
  - `skein-sim-model`: `Samples` holds each sample's time (`Series`, `Values`, `Rate`); a `Judgement` keeps its
    window and samples; `Metric::follows`; `plot`, each assert's plot as data.
  - `skein-sim`: `provenance`, read through the `Host` port (`System` on simhost, a fake in the tests);
    `RunDir::record_provenance` and `Recorded`'s provenance, t = 0 and version; `output::report`'s `Report`, with
    `report.md` (`markdown`) and the plots (`svg`).
  - `nixosConfigurations.simhost` sets `system.configurationRevision`.
- **Dependencies:** plotters 0.3.7 (default features off; `svg_backend`, `line_series`), with plotters-backend,
  plotters-svg and num-traits; skein-sim's serde_json moves from its dev-dependencies, and its tokio gets `process`.
- **Tests:** unit tests of each sample's time, the plots' data (points, buckets, shares, distributions, the axis), the
  SVG's marks, events, bounds and legend, `report.md` whole, the provenance from fake hosts (one a recorded
  transcript) and its record in `run.toml`; `skein-sim assess` writes the report; the VM test `sim-traffic` checks
  `report.md` against `asserts.csv`, each plot, and the provenance against what simhost says itself.
- **Docs:** 08 §2.6, §4; 07 §6; 12 §5 (S2.13b); ADR-110 and ADR-127 are marked.
