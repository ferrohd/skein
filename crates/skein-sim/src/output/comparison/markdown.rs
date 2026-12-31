// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A comparison's report as Markdown (ADR-173), `report.md`, as GitHub renders it: how many
//! comparisons held; the variants, the runs and what they ran on, a fact that differs between runs
//! marked; each row's verdict; then each comparison with its reasons, its pairs by seed and its
//! plot.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use skein_sim_model::comparison::{
    CONFIDENCE, CompareJudgement, MIN_PAIRS, Method, Rounded, Statistic,
};
use strum::VariantArray as _;

use super::{ComparisonReport, Outcome, Row, UNDEFINED, rows};
use crate::output::report::markdown::{cell, code, code_cell, label};
use crate::provenance::{Fact, FactName};

/// `report` as Markdown, with each comparison's plot: its path from the report.
///
/// # Errors
/// [`fmt::Error`] only if a value's `Display` fails, which none does.
pub(super) fn markdown(
    report: &ComparisonReport<'_>,
    plots: &[String],
) -> Result<String, fmt::Error> {
    let mut out = String::new();
    let held = report.judgements.iter().filter(|j| j.held()).count();
    writeln!(
        out,
        "# {}: {held} of {} comparisons held",
        report.comparisons.name(),
        report.judgements.len()
    )?;
    write_variants(&mut out, report)?;
    write_runs(&mut out, report)?;
    write_provenance(&mut out, report)?;
    write_verdicts(&mut out, report)?;
    writeln!(out, "\n## Comparisons")?;
    writeln!(
        out,
        "\nEach run's value is the aggregation of its samples in the window; a run of the variant \
         and one of a baseline with one seed are a pair. A ratio's estimate is the geometric mean \
         of the pairs' ratios, a difference's the mean of theirs, each with Student's t interval, \
         whose ends are one-sided {} % bounds; where a pair's value is infinite, or zero for a \
         ratio, the interval is from the least of the pairs' own values to the greatest. A \
         threshold holds if its whole interval keeps it, fails if none of it does, and is \
         inconclusive otherwise; fewer than {MIN_PAIRS} pairs, or a run without samples, give no \
         data (ADR-173).",
        Rounded(CONFIDENCE * 100.0)
    )?;
    for (index, (judgement, plot)) in report.judgements.iter().zip(plots).enumerate() {
        write_comparison(&mut out, report, index, judgement, plot)?;
    }
    Ok(out)
}

fn write_variants(out: &mut String, report: &ComparisonReport<'_>) -> fmt::Result {
    writeln!(
        out,
        "\n## Variants\n\n| Variant | Scenario | File | Runs | Seeds |\n|---|---|---|---|---|"
    )?;
    for (name, variant) in report.comparisons.variants() {
        let seeds: Vec<String> = report
            .runs
            .iter()
            .filter(|run| run.variant == *name)
            .map(|run| run.seed.to_string())
            .collect();
        writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            code_cell(name.as_str()),
            code_cell(variant.scenario().name().as_str()),
            code_cell(&variant.file().display().to_string()),
            seeds.len(),
            seeds.join(", ")
        )?;
    }
    Ok(())
}

fn write_runs(out: &mut String, report: &ComparisonReport<'_>) -> fmt::Result {
    writeln!(
        out,
        "\n## Runs\n\n| Variant | Seed | Nodes | Ended | Its asserts | t = 0 | Directory |\n\
         |---|---|---|---|---|---|---|"
    )?;
    for run in report.runs {
        let asserts = match run.asserts {
            (_, 0) => "none".to_owned(),
            (held, of) if held == of => format!("{held} of {of} held"),
            (held, of) => format!("**{held} of {of} held**"),
        };
        let start = run
            .recorded
            .start
            .map_or_else(|| "not recorded".to_owned(), |start| start.to_string());
        writeln!(
            out,
            "| {} | {} | {} | {} | {asserts} | {start} | {} |",
            code_cell(run.variant.as_str()),
            run.seed,
            run.nodes,
            cell(&run.ending.to_string()),
            code_cell(&run.dir.display().to_string())
        )?;
    }
    Ok(())
}

/// Each fact of what the runs ran on: its value, said once if every run has it, else each value
/// with its runs, marked.
fn write_provenance(out: &mut String, report: &ComparisonReport<'_>) -> fmt::Result {
    writeln!(out, "\n## Provenance\n\n| | |\n|---|---|")?;
    for &name in FactName::VARIANTS {
        let values = by_value(report, |run| match &run.recorded.provenance {
            Some(provenance) => match &provenance[name] {
                Fact::Known(text) => code(text),
                Fact::Unknown(why) => format!("not recorded: {why}"),
            },
            None => "not recorded: run.toml has none".to_owned(),
        });
        writeln!(out, "| {} | {} |", label(name), cell(&values))?;
    }
    let versions = by_value(report, |run| code(&run.recorded.skein_sim));
    writeln!(out, "| skein-sim | {} |", cell(&versions))
}

/// The runs' values of `of`: `value (every run)`, or each value with the runs that have it,
/// marked as differing.
fn by_value(report: &ComparisonReport<'_>, of: impl Fn(&super::ComparedRun) -> String) -> String {
    let mut values: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for run in report.runs {
        values
            .entry(of(run))
            .or_default()
            .push(format!("{} {}", run.variant, run.seed));
    }
    if values.len() == 1
        && let Some(value) = values.keys().next()
    {
        return format!("{value} (every run)");
    }
    let each: Vec<String> = values
        .into_iter()
        .map(|(value, runs)| format!("{value} ({})", runs.join(", ")))
        .collect();
    format!("**differs:** {}", each.join("; "))
}

fn write_verdicts(out: &mut String, report: &ComparisonReport<'_>) -> fmt::Result {
    writeln!(
        out,
        "\n## Verdicts\n\n\
         | Comparison | Against | Statistic | Pairs | Estimate | Interval | Threshold | Verdict |\n\
         |---|---|---|---|---|---|---|---|"
    )?;
    let mut last = None;
    for row in rows(report.judgements) {
        let name = row.compare.name().as_str();
        let compare = if last == Some(name) {
            String::new()
        } else {
            format!("[{name}](#{name})")
        };
        last = Some(name);
        let estimate = row.against.estimate(row.statistic).as_ref().ok();
        let point = estimate.map_or_else(
            || "–".to_owned(),
            |e| {
                e.point()
                    .map_or_else(|| UNDEFINED.to_owned(), |p| Rounded(p).to_string())
            },
        );
        let interval = estimate
            .and_then(|e| e.interval())
            .map_or_else(|| "–".to_owned(), |i| i.to_string());
        let threshold = match row.outcome {
            Outcome::Judged(bound, _) => code_cell(&bound.to_string()),
            Outcome::Reported => "–".to_owned(),
        };
        writeln!(
            out,
            "| {compare} | {} | {} | {} | {point} | {interval} | {threshold} | {} |",
            code_cell(row.against.baseline.as_str()),
            row.statistic,
            row.against.pairs.len(),
            outcome_markdown(&row, "")
        )?;
    }
    Ok(())
}

/// A row's outcome as the report writes it ([`Outcome::label`]), then `then`: one that did not
/// hold in bold.
fn outcome_markdown(row: &Row<'_>, then: &str) -> String {
    let label = row.outcome.label();
    if row.outcome.stands_out() {
        format!("**{label}{then}**")
    } else {
        format!("{label}{then}")
    }
}

fn write_comparison(
    out: &mut String,
    report: &ComparisonReport<'_>,
    index: usize,
    judgement: &CompareJudgement<'_>,
    plot: &str,
) -> fmt::Result {
    let compare = judgement.compare;
    let name = compare.name().as_str();
    writeln!(out, "\n### {name}\n\n{}", code(&compare.to_string()))?;
    let rows = rows(std::slice::from_ref(judgement));
    let values = report.values(index);
    for against in &judgement.against {
        writeln!(out, "\nAgainst {}:\n", code(against.baseline.as_str()))?;
        for row in rows
            .iter()
            .filter(|row| row.against.baseline == against.baseline)
        {
            writeln!(out, "- {} {}", outcome_markdown(row, ":"), row.reason())?;
        }
        writeln!(
            out,
            "\n| Seed | {} | {} | ratio | difference |\n|---|---|---|---|---|",
            code_cell(compare.variant().as_str()),
            code_cell(against.baseline.as_str())
        )?;
        let number = |value: Option<f64>| {
            value.map_or_else(|| "no samples".to_owned(), |v| Rounded(v).to_string())
        };
        for pair in &against.pairs {
            writeln!(
                out,
                "| {} | {} | {} | {} | {} |",
                pair.seed,
                number(pair.variant),
                number(pair.baseline),
                number(pair.statistic(Statistic::Ratio)),
                number(pair.statistic(Statistic::Difference))
            )?;
        }
        if !against.unpaired.is_empty() {
            let unpaired: Vec<String> = against
                .unpaired
                .iter()
                .map(|(variant, seed)| {
                    let value = values
                        .get(variant)
                        .and_then(|runs| runs.get(seed))
                        .copied()
                        .flatten();
                    format!(
                        "{} seed {seed} (value {})",
                        code(variant.as_str()),
                        number(value)
                    )
                })
                .collect();
            writeln!(
                out,
                "\nWithout a pair, not judged: {}.",
                unpaired.join(", ")
            )?;
        }
        let methods: Vec<&str> = Statistic::VARIANTS
            .iter()
            .filter_map(|&s| against.estimate(s).as_ref().ok())
            .filter(|e| e.method() == Method::EveryPair)
            .map(|e| <&str>::from(e.statistic()))
            .collect();
        if !methods.is_empty() {
            writeln!(
                out,
                "\nThe {} of a pair is not finite, so its interval is the pairs' own range.",
                methods.join(" and ")
            )?;
        }
    }
    writeln!(out, "\n![The plot of {name}]({plot})")
}
