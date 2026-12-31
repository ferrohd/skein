// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Tests of a comparison's report: its rows, its files and what the command line says.

use insta::assert_snapshot;
use skein_sim_model::comparison::{Comparisons, RunValues};
use skein_sim_model::testing::{node_count, static_node};

use super::*;
use crate::provenance::{Fact, FactName, Provenance};

/// The scenario of variant `name`: nodes 1 and 4 with EUDs, a probe from 1 to 4.
fn scenario(name: &str) -> String {
    format!(
        "name = \"chain-{name}\"\nduration_s = 60\nseed = 1\n{}eud = {{ attached = true }}\n\
         {}eud = {{ attached = true }}\n\
         [[traffic]]\nkind = \"probe\"\nname = \"p\"\nfrom = 1\nto = 4\n",
        static_node(1, 0.0),
        static_node(4, 100.0)
    )
}

/// Variants `fast` and `stock`; a comparison of the median delay that holds, one that fails, and
/// one only reported.
fn comparisons() -> Comparisons {
    let text = "name = \"repair\"\n[variants]\n\
         fast = { scenario = \"fast.toml\" }\nstock = { scenario = \"stock.toml\" }\n\
         [[compare]]\nname = \"faster\"\nmetric = \"delay_s\"\nflow = \"p\"\naggregation = \"med\"\n\
         variant = \"fast\"\nbaselines = [\"stock\"]\nthresholds = [\"ratio < 1\"]\n\
         [[compare]]\nname = \"twice-as-fast\"\nmetric = \"delay_s\"\nflow = \"p\"\n\
         aggregation = \"med\"\nvariant = \"fast\"\nbaselines = [\"stock\"]\n\
         thresholds = [\"ratio <= 0.25\", \"difference < -2\"]\n\
         [[compare]]\nname = \"gain\"\nmetric = \"delay_s\"\nflow = \"p\"\naggregation = \"max\"\n\
         variant = \"fast\"\nbaselines = [\"stock\"]\n";
    let (fast, stock) = (scenario("fast"), scenario("stock"));
    Comparisons::from_text(text, &[("fast.toml", &fast), ("stock.toml", &stock)])
        .unwrap_or_else(|e| panic!("{e}"))
}

/// `run.toml` of a run that started at 18:30:05.25 UTC and whose duration elapsed, on kernel
/// `kernel`.
fn recorded(kernel: &str) -> Recorded {
    let kernel = kernel.to_owned();
    Recorded {
        nodes: node_count(2),
        skein_sim: "0.0.0".to_owned(),
        provenance: Some(Provenance::from_fn(|name| match name {
            FactName::Revision => Fact::Unknown("no configurationRevision".to_owned()),
            FactName::Nixos => Fact::Known("26.11.20261203.dd3cfca".to_owned()),
            FactName::Kernel => Fact::Known(kernel.clone()),
            FactName::BatmanAdv => Fact::Known("2025.4".to_owned()),
            FactName::FastRepair => Fact::Unknown("no such file | none".to_owned()),
        })),
        start: Some("2026-12-22T18:30:05.25Z".parse().expect("a time")),
        ending: Some(Ok(RunEnding::Elapsed)),
    }
}

/// Seeds 1–3 of `fast`, delays of 0.8, 1.1 and 0.9 s, and of `stock`, 2.5, 3.0 and 2.2 s, the same
/// for every comparison; `stock`'s seed 3 on another kernel, and a fourth run of `fast` without
/// a pair.
fn runs() -> Vec<ComparedRun> {
    let run = |variant: &str, seed: u64, value: f64, kernel: &str| ComparedRun {
        dir: PathBuf::from(format!("/runs/{variant}-{seed}")),
        variant: VariantName::try_from(variant.to_owned()).expect("a variant"),
        seed: Seed::from(seed),
        nodes: 2,
        ending: RunEnding::Elapsed,
        recorded: recorded(kernel),
        values: vec![Some(value); 3],
        asserts: (0, 0),
    };
    vec![
        run("fast", 1, 0.8, "7.3.9"),
        run("fast", 2, 1.1, "7.3.9"),
        run("fast", 3, 0.9, "7.3.9"),
        run("fast", 4, 1.0, "7.3.9"),
        run("stock", 1, 2.5, "7.3.9"),
        run("stock", 2, 3.0, "7.3.9"),
        run("stock", 3, 2.2, "7.4.1"),
    ]
}

/// Each comparison of `comparisons` judged by `runs`, as the command does.
fn judged<'c>(comparisons: &'c Comparisons, runs: &[ComparedRun]) -> Vec<CompareJudgement<'c>> {
    comparisons
        .compares()
        .iter()
        .enumerate()
        .map(|(index, compare)| {
            let mut values = RunValues::new();
            for run in runs {
                values
                    .entry(run.variant.clone())
                    .or_default()
                    .insert(run.seed, run.values[index]);
            }
            compare.judge(&values)
        })
        .collect()
}

#[test]
fn the_report_has_a_row_per_threshold_then_per_statistic_reported() {
    let tmp = tempfile::tempdir().expect("a directory");
    let comparisons = comparisons();
    let runs = runs();
    let judgements = judged(&comparisons, &runs);
    let report = ComparisonReport {
        comparisons: &comparisons,
        runs: &runs,
        judgements: &judgements,
    };
    let out = tmp.path().join("compared");
    let written = write(&out, &report).expect("written");
    assert_eq!(
        written,
        Written {
            compares: out.join("compare.csv"),
            markdown: out.join("report.md"),
        }
    );
    let text = fs::read_to_string(&written.compares).expect("the verdicts");
    // Each row's columns from `compare` to `pairs`, then `threshold` and `verdict`.
    let rows: Vec<String> = text
        .lines()
        .map(|line| {
            let columns: Vec<&str> = line.split(',').collect();
            [&columns[..7], &columns[11..13]].concat().join(",")
        })
        .collect();
    assert_eq!(
        rows,
        [
            "compare,metric,aggregation,variant,baseline,statistic,pairs,threshold,verdict",
            "faster,delay_s,med,fast,stock,ratio,3,ratio < 1,pass",
            "faster,delay_s,med,fast,stock,difference,3,,reported",
            "twice-as-fast,delay_s,med,fast,stock,ratio,3,ratio <= 0.25,fail",
            "twice-as-fast,delay_s,med,fast,stock,difference,3,difference < -2,inconclusive",
            "gain,delay_s,max,fast,stock,ratio,3,,reported",
            "gain,delay_s,max,fast,stock,difference,3,,reported",
        ]
    );
    assert!(out.join("plots/faster.svg").is_file());
    assert!(out.join("plots/gain.svg").is_file());
    let again = write(&out, &report);
    assert!(
        matches!(&again, Err(OutputError::NotEmpty(p)) if *p == out),
        "{again:?}"
    );
}

#[test]
fn a_row_holds_the_estimate_its_interval_and_method_to_full_precision() {
    let comparisons = comparisons();
    let runs = runs();
    let judgements = judged(&comparisons, &runs);
    let rows = rows(&judgements);
    let row = rows.first().expect("a row");
    let record = record(row);
    let number = |text: Option<String>| text.expect("a number").parse::<f64>().expect("a number");
    assert!((number(record.estimate) - 0.363_424_118_566_427_9).abs() < 1e-12);
    assert!((number(record.low) - 0.295_340_223_520_821_95).abs() < 1e-12);
    assert!((number(record.high) - 0.447_203_189_532_608_3).abs() < 1e-12);
    assert_eq!(record.method, Some("t"));
    assert_eq!(
        record.reason,
        "ratio = 0.3634, 90 % interval 0.2953 to 0.4472 (Student's t, 3 pairs): < 1"
    );
}

/// Every run's value 0: no pair has a ratio (0/0), so the ratio's estimate is undefined.
#[test]
fn a_statistic_no_pair_defines_is_nan_without_an_interval_in_both_files() {
    let comparisons = comparisons();
    let runs: Vec<ComparedRun> = runs()
        .into_iter()
        .map(|run| ComparedRun {
            values: vec![Some(0.0); 3],
            ..run
        })
        .collect();
    let judgements = judged(&comparisons, &runs);
    let rows = rows(&judgements);
    let record = record(rows.first().expect("the ratio's row"));
    assert_eq!(
        (
            record.estimate.as_deref(),
            record.low.as_deref(),
            record.high.as_deref(),
            record.method
        ),
        (Some("NaN"), None, None, Some("every-pair"))
    );
    let report = ComparisonReport {
        comparisons: &comparisons,
        runs: &runs,
        judgements: &judgements,
    };
    let plots: Vec<String> = judgements
        .iter()
        .map(|j| format!("plots/{}", j.compare.name().plot_file_name()))
        .collect();
    let markdown = markdown::markdown(&report, &plots).expect("rendered");
    let row = markdown
        .lines()
        .find(|line| line.starts_with("| [faster](#faster) |"))
        .expect("the ratio's row");
    let cells: Vec<&str> = row.split('|').map(str::trim).collect();
    // Comparison, against, statistic, pairs, then the estimate and its interval.
    assert_eq!(
        cells[1..7],
        ["[faster](#faster)", "`stock`", "ratio", "3", "NaN", "–"],
        "{row}"
    );
}

#[test]
fn the_summary_says_each_row_and_how_many_comparisons_held() {
    let comparisons = comparisons();
    let runs = runs();
    let judgements = judged(&comparisons, &runs);
    let report = ComparisonReport {
        comparisons: &comparisons,
        runs: &runs,
        judgements: &judgements,
    };
    let mut summary = String::new();
    write_summary(&mut summary, &report).expect("written");
    assert_eq!(
        summary,
        "comparisons (7 runs: 4 of fast, 3 of stock):\n  \
         pass          faster against stock  ratio = 0.3634, 90 % interval 0.2953 to 0.4472 \
         (Student's t, 3 pairs): < 1\n  \
         reported      faster against stock  difference = -1.633, 90 % interval -2.148 to -1.118 \
         (Student's t, 3 pairs)\n  \
         FAIL          twice-as-fast against stock  ratio = 0.3634, 90 % interval 0.2953 to \
         0.4472 (Student's t, 3 pairs): not <= 0.25\n  \
         INCONCLUSIVE  twice-as-fast against stock  difference = -1.633, 90 % interval -2.148 to \
         -1.118 (Student's t, 3 pairs): not all of it < -2\n  \
         reported      gain against stock  ratio = 0.3634, 90 % interval 0.2953 to 0.4472 \
         (Student's t, 3 pairs)\n  \
         reported      gain against stock  difference = -1.633, 90 % interval -2.148 to -1.118 \
         (Student's t, 3 pairs)\n\
         2 of 3 comparisons held\n"
    );
}

#[test]
fn report() {
    let comparisons = comparisons();
    let runs = runs();
    let judgements = judged(&comparisons, &runs);
    let report = ComparisonReport {
        comparisons: &comparisons,
        runs: &runs,
        judgements: &judgements,
    };
    let plots: Vec<String> = judgements
        .iter()
        .map(|j| format!("plots/{}", j.compare.name().plot_file_name()))
        .collect();
    assert_snapshot!(markdown::markdown(&report, &plots).expect("rendered"));
}

#[test]
fn a_plot_draws_every_run_each_pair_and_the_bounds() {
    let comparisons = comparisons();
    let runs = runs();
    let judgements = judged(&comparisons, &runs);
    let report = ComparisonReport {
        comparisons: &comparisons,
        runs: &runs,
        judgements: &judgements,
    };
    let svg = svg::svg(&judgements[0], &report.values(0)).expect("drawn");
    assert!(svg.starts_with("<svg") && svg.trim_end().ends_with("</svg>"));
    // Seven runs, three pairs' ratios, and the legend's dot of each panel.
    assert_eq!(svg.matches("<circle").count(), 7 + 3 + 2, "{svg}");
    // A grey line per seed's pair, and the legend's.
    assert_eq!(svg.matches("stroke=\"#969696\"").count(), 3 + 1, "{svg}");
    for label in [
        "fast",
        "stock",
        "against stock",
        "bound: ratio &lt; 1",
        "estimate and interval",
    ] {
        assert!(svg.contains(label), "{label}: {svg}");
    }
}
