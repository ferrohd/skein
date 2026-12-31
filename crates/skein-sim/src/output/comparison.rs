// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A comparison's report (ADR-173): `skein-sim compare FILE RUN-DIR… --out DIR` names its
//! directory; by default it is `COMPARISONS_DIR/<name>/<UTC time>/`, to the millisecond, as a
//! run's. It holds
//! - `compare.csv`, a row for each threshold of each comparison against each baseline, and one for
//!   each statistic no threshold bounds (`reported`), whose columns are `CompareRecord`'s fields:
//!   the comparison, its metric and aggregation, the variant and the baseline, the statistic, how
//!   many pairs, the estimate and its interval's ends (empty without them; the estimate `NaN` for a
//!   statistic no pair defines), the method (`t` or `every-pair`), the threshold (empty for a
//!   reported one), the `verdict`, `pass`, `fail`, `inconclusive`, `no-data` or `reported`, and the
//!   `reason`;
//! - `plots/<compare>.svg`, the plot of each comparison (`svg`): each run's value by variant, each
//!   seed's pairs joined, and beside it each pair's statistic with the estimate and its interval;
//! - `report.md`, which says it all with the variants, the runs, what they ran on and each
//!   comparison's pairs (`markdown`).
//!
//! [`write_summary`] says the verdicts on the command line.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use skein_sim_model::comparison::{
    Against, Bound, Compare, CompareJudgement, CompareVerdict, ComparisonName, Comparisons,
    Estimate, Statistic, VariantName,
};
use skein_sim_model::ids::Seed;
use strum::VariantArray as _;

use super::columns::columns;
use super::{OutputError, Recorded, RunEnding};
use crate::fs::{FileMode, create_new_with, refuse_non_empty};

mod markdown;
mod svg;

/// Where comparisons' reports go by default: simhost's state directory for skein-sim.
pub(crate) const COMPARISONS_DIR: &str = "/var/lib/skein-sim/comparisons";

/// The comparisons' verdicts, in the report's directory.
const COMPARES: &str = "compare.csv";
/// The report in Markdown.
const MARKDOWN: &str = "report.md";
/// The comparisons' plots.
const PLOTS: &str = "plots";

/// The directory of a report of `comparisons` made at `now` when `--out` names none:
/// `COMPARISONS_DIR/<name>/<YYYYMMDD>T<HHMMSS.mmm>Z`, in UTC.
#[must_use]
pub fn default_path(comparisons: &ComparisonName, now: Timestamp) -> PathBuf {
    Path::new(COMPARISONS_DIR)
        .join(comparisons.as_str())
        .join(now.strftime("%Y%m%dT%H%M%S%.3fZ").to_string())
}

/// A run a comparison takes: its directory, its variant and seed, as its `run.toml` records it,
/// and what it gives each comparison.
#[derive(Debug, Clone)]
pub struct ComparedRun {
    /// Its directory.
    pub dir: PathBuf,
    /// Its variant: that of its scenario.
    pub variant: VariantName,
    /// Its seed.
    pub seed: Seed,
    /// Its size.
    pub nodes: usize,
    /// How it ended.
    pub ending: RunEnding,
    /// What its `run.toml` records.
    pub recorded: Recorded,
    /// Each comparison's value of it, in the file's order: the aggregation of its samples, `None`
    /// without any.
    pub values: Vec<Option<f64>>,
    /// How many of its own asserts held, and of how many.
    pub asserts: (usize, usize),
}

/// What a comparison's report says.
#[derive(Debug, Clone, Copy)]
pub struct ComparisonReport<'a> {
    /// The comparison file.
    pub comparisons: &'a Comparisons,
    /// Its runs, in the command line's order.
    pub runs: &'a [ComparedRun],
    /// Its comparisons, judged, in the file's order.
    pub judgements: &'a [CompareJudgement<'a>],
}

impl ComparisonReport<'_> {
    /// The runs' values of the comparison at `index` in the file, each variant's by seed.
    fn values(&self, index: usize) -> BTreeMap<&VariantName, BTreeMap<Seed, Option<f64>>> {
        let mut values: BTreeMap<&VariantName, BTreeMap<Seed, Option<f64>>> = BTreeMap::new();
        for run in self.runs {
            let value = run.values.get(index).copied().flatten();
            values
                .entry(&run.variant)
                .or_default()
                .insert(run.seed, value);
        }
        values
    }
}

/// The files of a comparison's report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The verdicts.
    pub compares: PathBuf,
    /// The report in Markdown.
    pub markdown: PathBuf,
}

/// A row of `compare.csv` as it is written (`S`: `&str`) and read back (`String`): its fields are
/// the file's columns, which [`columns`] takes from the owned one's `Deserialize`.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompareRecord<S> {
    compare: S,
    metric: S,
    aggregation: String,
    variant: S,
    baseline: S,
    statistic: S,
    pairs: u64,
    /// As the reason's numbers are not: the shortest text that reads back as the number, `inf` for
    /// an infinite one.
    estimate: Option<String>,
    low: Option<String>,
    high: Option<String>,
    method: Option<S>,
    threshold: Option<String>,
    verdict: S,
    reason: String,
}

/// What a row says of a statistic against a baseline: a threshold's verdict, or the statistic
/// reported.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Outcome {
    /// A threshold's verdict.
    Judged(Bound, CompareVerdict),
    /// No threshold bounds the statistic.
    Reported,
}

impl Outcome {
    /// The report's `verdict`.
    const fn kind(self) -> &'static str {
        match self {
            Self::Judged(_, verdict) => verdict.kind(),
            Self::Reported => "reported",
        }
    }

    /// As the report says it: its kind, in capitals unless it passed or is only reported, so a
    /// threshold that did not hold stands out: `pass`, `FAIL`, `INCONCLUSIVE`, `NO DATA`.
    fn label(self) -> Cow<'static, str> {
        match self {
            Self::Judged(_, CompareVerdict::Pass) | Self::Reported => Cow::Borrowed(self.kind()),
            Self::Judged(
                _,
                CompareVerdict::Fail | CompareVerdict::Inconclusive | CompareVerdict::NoData,
            ) => Cow::Owned(self.kind().to_uppercase().replace('-', " ")),
        }
    }

    /// Whether it stands out: a threshold that did not hold.
    const fn stands_out(self) -> bool {
        match self {
            Self::Judged(_, CompareVerdict::Pass) | Self::Reported => false,
            Self::Judged(
                _,
                CompareVerdict::Fail | CompareVerdict::Inconclusive | CompareVerdict::NoData,
            ) => true,
        }
    }
}

/// A row of the report: a statistic of a comparison against a baseline, and what it says.
#[derive(Debug, Clone, Copy)]
struct Row<'a> {
    compare: &'a Compare,
    against: &'a Against,
    statistic: Statistic,
    outcome: Outcome,
}

impl Row<'_> {
    /// Why, as the report writes it.
    fn reason(&self) -> String {
        let estimate = self.against.estimate(self.statistic);
        match (self.outcome, estimate) {
            (Outcome::Judged(bound, verdict), _) => verdict.reason(bound, estimate).to_string(),
            (Outcome::Reported, Ok(estimate)) => estimate.to_string(),
            (Outcome::Reported, Err(no_data)) => no_data.to_string(),
        }
    }
}

/// The report's rows of `judgements`: for each comparison and baseline, a row for each threshold,
/// then one for each statistic no threshold bounds.
fn rows<'a>(judgements: &'a [CompareJudgement<'a>]) -> Vec<Row<'a>> {
    let mut rows = Vec::new();
    for judgement in judgements {
        for against in &judgement.against {
            let row = |statistic, outcome| Row {
                compare: judgement.compare,
                against,
                statistic,
                outcome,
            };
            for &(bound, verdict) in &against.verdicts {
                rows.push(row(bound.statistic(), Outcome::Judged(bound, verdict)));
            }
            for &statistic in Statistic::VARIANTS {
                let bounded = against
                    .verdicts
                    .iter()
                    .any(|(bound, _)| bound.statistic() == statistic);
                if !bounded {
                    rows.push(row(statistic, Outcome::Reported));
                }
            }
        }
    }
    rows
}

/// Writes `report` into `dir`, which is made, and must not hold anything: a report never writes
/// over another's.
///
/// # Errors
/// [`OutputError::NotEmpty`] if `dir` holds anything; [`OutputError::ComparePlot`] if a plot cannot
/// be drawn; [`OutputError::Io`] if a file cannot be written; [`OutputError::Columns`] if
/// `compare.csv`'s record names no columns, a bug.
pub fn write(dir: &Path, report: &ComparisonReport<'_>) -> Result<Written, OutputError> {
    refuse_non_empty(dir).map_err(|refused| OutputError::refused(dir, refused))?;
    fs::create_dir_all(dir).map_err(|e| OutputError::io("create", dir, e))?;
    let compares = write_compares(dir, report.judgements)?;
    let mut plots = Vec::new();
    for (index, judgement) in report.judgements.iter().enumerate() {
        let name = judgement.compare.name();
        let svg = svg::svg(judgement, &report.values(index)).map_err(|source| {
            OutputError::ComparePlot {
                compare: name.clone(),
                source,
            }
        })?;
        let relative = Path::new(PLOTS).join(name.plot_file_name());
        let path = dir.join(&relative);
        fs::create_dir_all(dir.join(PLOTS))
            .and_then(|()| create_new_with(&path, svg.as_bytes(), FileMode::STD))
            .map_err(|e| OutputError::io("write", &path, e))?;
        plots.push(relative.display().to_string());
    }
    let markdown = dir.join(MARKDOWN);
    let text = markdown::markdown(report, &plots)
        .map_err(|e| OutputError::io("write", &markdown, io::Error::other(e)))?;
    create_new_with(&markdown, text.as_bytes(), FileMode::STD)
        .map_err(|e| OutputError::io("write", &markdown, e))?;
    Ok(Written { compares, markdown })
}

/// Writes `compare.csv` of `judgements` into `dir`, and returns it.
fn write_compares(dir: &Path, judgements: &[CompareJudgement<'_>]) -> Result<PathBuf, OutputError> {
    let path = dir.join(COMPARES);
    let io_error = |e| OutputError::io("write", &path, e);
    let columns = columns::<CompareRecord<String>>()?;
    let file = File::create_new(&path).map_err(io_error)?;
    let mut csv = csv::WriterBuilder::new()
        .has_headers(false)
        .from_writer(file);
    let csv_error = |e: csv::Error| OutputError::io("write", &path, io::Error::other(e));
    csv.write_record(columns).map_err(csv_error)?;
    for row in rows(judgements) {
        csv.serialize(record(&row)).map_err(csv_error)?;
    }
    csv.flush().map_err(io_error)?;
    Ok(path)
}

/// The report's estimate of a statistic no pair defines ([`Estimate::Undefined`]): how Rust prints
/// `f64::NAN`, which the report wrote when the estimate's point was one, kept so its bytes do not
/// change.
const UNDEFINED: &str = "NaN";

/// `row` as a row of `compare.csv`.
fn record<'a>(row: &Row<'a>) -> CompareRecord<&'a str> {
    let estimate = row.against.estimate(row.statistic).as_ref().ok().copied();
    let interval = estimate.and_then(Estimate::interval);
    CompareRecord {
        compare: row.compare.name().as_str(),
        metric: row.compare.metric().kind().into(),
        aggregation: row.compare.aggregation().to_string(),
        variant: row.compare.variant().as_str(),
        baseline: row.against.baseline.as_str(),
        statistic: row.statistic.into(),
        pairs: u64::try_from(row.against.pairs.len()).unwrap_or(u64::MAX),
        estimate: estimate.map(|estimate| {
            estimate
                .point()
                .map_or_else(|| UNDEFINED.to_owned(), |point| point.to_string())
        }),
        low: interval.map(|interval| interval.low.to_string()),
        high: interval.map(|interval| interval.high.to_string()),
        method: estimate.map(|estimate| estimate.method().kind()),
        threshold: match row.outcome {
            Outcome::Judged(bound, _) => Some(bound.to_string()),
            Outcome::Reported => None,
        },
        verdict: row.outcome.kind(),
        reason: row.reason(),
    }
}

/// Writes the comparisons' verdicts into `out` as the command line says them: the runs by variant,
/// a line per row, then how many comparisons held.
///
/// # Errors
/// [`fmt::Error`] if `out` refuses the text.
pub fn write_summary(out: &mut impl fmt::Write, report: &ComparisonReport<'_>) -> fmt::Result {
    let mut by_variant: BTreeMap<&VariantName, usize> = BTreeMap::new();
    for run in report.runs {
        let count = by_variant.entry(&run.variant).or_default();
        *count = count.saturating_add(1);
    }
    let runs: Vec<String> = by_variant
        .iter()
        .map(|(variant, count)| format!("{count} of {variant}"))
        .collect();
    writeln!(
        out,
        "comparisons ({} runs: {}):",
        report.runs.len(),
        runs.join(", ")
    )?;
    let rows = rows(report.judgements);
    let label_width = rows
        .iter()
        .map(|row| row.outcome.label().len())
        .max()
        .unwrap_or_default();
    for row in &rows {
        writeln!(
            out,
            "  {:<label_width$}  {} against {}  {}",
            row.outcome.label(),
            row.compare.name(),
            row.against.baseline,
            row.reason(),
        )?;
    }
    let held = report.judgements.iter().filter(|j| j.held()).count();
    writeln!(
        out,
        "{held} of {} comparisons held",
        report.judgements.len()
    )
}

#[cfg(test)]
mod tests;
