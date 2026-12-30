# ADR-127 Asserts in the simulator: k6 thresholds on metrics of the run's files, judged when the run ends **[Amended by ADR-133: items 1 and 2, the routing metrics; ADR-135: items 1 and 7, the report, its plots and its provenance; ADR-140: item 4, `delivered` of a broadcast; ADR-173: items 1 and 8, comparisons across runs and their exit status]**

- **Status:** Accepted
- **Date:** 2026-12-24
- **Amends / supersedes:** amends ADR-092 item 5 (the `[[assert]]` table and its metrics) and ADR-110 item 8 (the
  run's directory gets `report/`, and `run.toml` when a run was stopped); 08 §2.4, §2.6, §4; 12 §5 (S2.13 split into
  S2.13a–c)
- **Issue / PR:** #39 (S2.13a)

## Decision
Owner decisions while planning S2.13.
1. **S2.13 in three parts:**
   - **S2.13a:** the assertions engine: the `[[assert]]` table, the metrics of the flows' files and of the airtime,
     the verdicts, `skein-sim assess`, and the exit status.
   - **S2.13b:** the Markdown report with plots (plotters' SVG backend alone: default features off, `svg_backend` and
     `line_series`) and its provenance: the flake revision from `nixos-version --json` (`configurationRevision`,
     which only `hosts/simhost` sets) and each node's `fast_repair` from sysfs.
   - **S2.13c:** the routing and radar metrics of `metrics/*.csv` and `events.csv`, and batman-adv's fragment counters
     for T25.

   Comparisons across runs (T2's 1.5×, T3's gain over stock, T12's matrix) come later, in an issue of their own.
2. **An `[[assert]]` table** names a `metric`, what to take of the run, when, and its `thresholds`:
   - `name`: as a flow's (lowercase words joined by hyphens, unique); else `<metric>-<n>`, the metric with hyphens
     for underscores, n its position among the asserts from 1;
   - `flow`: the flow it measures, required by every metric but the airtime's, and of a kind the metric measures;
   - `sender`, `receiver`: only a flow's datagrams or seconds from, or to, that node (`[[nodes]]` only, as events);
   - `event`: `reroute_s` only, and required: the kind of event it follows;
   - `band`: the airtime's only; both bands otherwise;
   - `start_s`, `duration_s`: a window, as a flow's (from 0, until the end of the run by default; it starts before
     the end);
   - `thresholds`: at least one.

   A key a metric does not take is refused, as is any value the scenario does not have.
3. **Thresholds are k6's:** `"<aggregation> <comparison> <number>"`, each judged on its own: `["p(95) < 1.5",
   "max < 3"]`.
   - A metric's samples are numbers (a trend) or yes and no (a rate). A trend takes `avg`, `min`, `max`, `med`,
     `p(N)` and `count`; a rate takes `rate` (the share of yes) and `count`.
   - `p(N)` is the nearest rank, the ⌈N·n/100⌉-th smallest of n samples, with 0 < N ≤ 100 and at most three decimals;
     `med` is `p(50)`.
   - The comparisons are `<`, `<=`, `>`, `>=` and `==`; the bound is a finite number in the metric's unit.
4. **The metrics of S2.13a,** each sample within the assert's window, from the run's t = 0:
   - **`delivered`** (rate): for each datagram sent in the window, whether each expected receiver got it, whenever it
     arrived. A datagram to a node expects that node; one to a group every other EUD of the run (`cot`, `geochat`) or
     every other node (`ptt`).
   - **`delay_s`:** each received datagram sent in the window: its arrival less its sending (RFC 7679).
   - **`pdv_s`:** the same less the lowest of its sender and receiver in the window (RFC 5481's PDV).
   - **`gap_s`:** each silence between two arrivals in the window at a receiver from a sender.
   - **`reroute_s`:** for each event of the kind in the window and each pair that got a datagram before it, the
     longest silence from the gap that spans the event to the next such event, or the window's end (RFC 6412's
     loss-of-connectivity period); infinite if nothing arrived after it. The event's time is when it started:
     `events.csv`'s `t_s` plus its `late_ms`.
   - **`throughput_mbps`:** a datagram flow's megabits at each receiver in each whole second of the window, from its
     start, a second without any counted as 0; a stream flow's `received` seconds within the window.
   - **`completed`** (rate), **`handshake_s`**, **`ttfb_s`**, **`ttlb_s`:** each session started in the window:
     whether it completed, and the time from its start to the end of its handshake, its response's first byte or its
     last, if it got there (ADR-126).
   - **`control_pct`, `flood_pct`, `busy_pct`:** each band's second of `channel.csv` that starts in the window: the
     control traffic's share of the airtime (REQ-NET-06), the floods', the medium's busy share (ADR-113).

   `reroute_s` and `throughput_mbps` take the window cut to the flow's own, so a flow that ended is not a broken one.
5. **A threshold without samples fails, as `no-data`.** A verdict is `pass`, `fail` or `no-data`, with the
   aggregation and the reason.
6. **When:** at the end of `skein-sim run`, whether its duration elapsed or it was stopped; a run stopped early has no
   samples after its stop, which `run.toml` records (`stopped_s`) and the report notes. A run that failed is not
   judged. `skein-sim assess <run-dir> [--out DIR] [--scenario FILE]` judges a run again: its own scenario's asserts,
   or another scenario's whose nodes and flows (names and kinds, in order) are the run's.
7. **What it writes:** `report/asserts.csv` in the run's directory (or `--out`), never written over:
   `assert,metric,threshold,value,samples,verdict,reason`, a row per threshold; a summary on stdout. S2.17 copies the
   run's directory to `sim/reports/` (08 §2.6). `skein-sim check` lists the asserts.
8. **The exit status:** 0 if every assert held (or there are none), 1 if one did not, 2 if the command failed.
9. **Where (ADR-114 item 6):** `skein-sim-model` parses and checks the table and computes the verdicts from records
   in memory; the records of the flows' files (`records`) move into it, so the testbed writes what the model reads.
   `skein-sim` reads the files, each with the columns it was written with, and writes the report.
10. **Tests:** each metric on hand-made records, worked out by hand; the VM test `sim-traffic` judges a run whose
    asserts include one built to fail, and its script works out the values again from the files.

## Why
- **k6's form:** the metric is one name, its aggregations are the thresholds; 08's first form (`metric =
  "default_route_switch_s_max"`, `max = 30`) needed a metric name per aggregation and a key per comparison. k6 is
  the form engineers who write load tests know.
- **Nearest rank:** every percentile is a sample that happened, the same in any tool that sorts, and a test can work
  it out in integers. An interpolated one depends on the method.
- **`no-data` fails:** a run that measured nothing proves nothing; a flow that never ran would pass otherwise.
- **Three exit statuses:** CI tells a broken network (1) from a broken run (2).
- **The records in the model:** one definition of what a row says, which the testbed writes and the engine reads; the
  model stays free of files (ADR-114).
- **The reroute to the next event:** each event is judged by its own outage, and an outage that never ends is
  infinite, which fails any finite bound.
- **Windows cut to the flow:** throughput seconds after a flow ended, and an event after it, say nothing about it.
- **The stop time in `run.toml`:** a stopped run's samples end at the stop, so its empty seconds are not counted as
  zero throughput, nor its last outage as infinite.

## Rejected alternatives
- **08's first form:** see *Why*.
- **Interpolated percentiles** (k6's own): see *Why*.
- **`no-data` passing,** or an error: see *Why*. It is a verdict of the assert, not a failure of the command.
- **One exit status for every failure:** see *Why*.
- **Evaluating in `skein-sim`:** ADR-114 item 6 puts the asserts in the model.
- **A dataframe library to read the files:** a large dependency for files the testbed writes itself.
- **Judging a failed run:** its files stop wherever it failed; its asserts would judge the failure.

## Consequences
- **Code:**
  - `skein-sim-model`: `scenario::asserts` (the table and its check), `records` (what the files say), `verdict` (the
    samples, the aggregations and the verdicts), `Traffic::measure`.
  - `skein-sim`: `testbed::measured` and each file's reader beside its writer; `output::report`; `RunDir::open`,
    `recorded` and `report`; `Ending::Stopped` and `RunEnding::Stopped` with their time; `skein-sim assess`, the
    asserts in `check`, and the exit statuses.
- **Tests:** unit tests of every metric, threshold and refusal; `skein-sim assess` on a run's directory made by hand;
  the VM test `sim-traffic`, whose run now ends by itself.
- **Docs:** 08 §2.4, §2.6, §4; 07 §6; 12 §5 (S2.13a–c); ADR-092 and ADR-110 are marked.
