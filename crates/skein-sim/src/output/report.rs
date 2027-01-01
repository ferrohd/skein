// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's report (ADR-127, ADR-135): its directory, `report/` in the run's by default, holds
//! - `asserts.csv`, a row for each threshold of each assert, whose columns are `AssertRecord`'s
//!   fields: the assert, its metric and the threshold, the `value` the samples aggregate to (empty
//!   without any), how many `samples` there were, the `verdict`, `pass`, `fail` or `no-data`, and
//!   the `reason`;
//! - `plots/<assert>.svg`, the plot of each assert with samples ([`skein_sim_model::plot`]);
//! - `report.md`, which says it all with the run, what it ran on and its events as played
//!   (`markdown`).
//!
//! [`write_summary`] says the verdicts on the command line.

use std::borrow::Cow;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use skein_sim_model::plot;
use skein_sim_model::records::PlayedEvent;
use skein_sim_model::scenario::Run;
use skein_sim_model::verdict::{Judgement, Verdict};

use super::columns::columns;
use super::{OutputError, Recorded, RunEnding};
use crate::fs::{FileMode, create_new_with, refuse_non_empty};

pub(super) mod markdown;
pub(super) mod svg;

pub use svg::DrawError;

/// The asserts' verdicts, in the report's directory.
const ASSERTS: &str = "asserts.csv";
/// The report in Markdown.
const MARKDOWN: &str = "report.md";
/// The asserts' plots.
const PLOTS: &str = "plots";

/// A row of `asserts.csv` as it is written (`S`: `&str`) and read back (`String`): its fields are
/// the file's columns, which [`columns`] takes from the owned one's `Deserialize`.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AssertRecord<S> {
    assert: S,
    metric: S,
    threshold: String,
    /// As the reason writes it: the shortest text that reads back as the number, `inf` for an
    /// infinite one.
    value: Option<String>,
    samples: u64,
    verdict: S,
    reason: String,
}

/// What a run's report says.
#[derive(Debug, Clone, Copy)]
pub struct Report<'a> {
    /// The run.
    pub run: &'a Run,
    /// What its `run.toml` records.
    pub recorded: &'a Recorded,
    /// How it ended, which bounds its samples.
    pub ending: RunEnding,
    /// Its asserts, judged.
    pub judgements: &'a [Judgement<'a>],
    /// Its events as played.
    pub events: &'a [PlayedEvent],
}

/// The files of a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The verdicts.
    pub asserts: PathBuf,
    /// The report in Markdown.
    pub markdown: PathBuf,
}

/// Writes `report` into `dir`, which is made, and must not hold anything: a report never writes
/// over another's.
///
/// # Errors
/// [`OutputError::NotEmpty`] if `dir` holds anything; [`OutputError::Plot`] if an assert's plot
/// cannot be drawn; [`OutputError::Io`] if a file cannot be written; [`OutputError::Columns`] if
/// `asserts.csv`'s record names no columns, a bug.
pub fn write(dir: &Path, report: &Report<'_>) -> Result<Written, OutputError> {
    refuse_non_empty(dir).map_err(|refused| OutputError::refused(dir, refused))?;
    fs::create_dir_all(dir).map_err(|e| OutputError::io("create", dir, e))?;
    let asserts = write_asserts(dir, report.judgements)?;
    let mut plots = Vec::new();
    for judgement in report.judgements {
        let Some(plot) = plot::plot(judgement, report.events) else {
            plots.push(None);
            continue;
        };
        let name = judgement.assert().name();
        let svg = svg::svg(
            &plot,
            name.as_str(),
            judgement.assert().metric().kind().into(),
        )
        .map_err(|source| OutputError::Plot {
            assert: name.clone(),
            source,
        })?;
        let relative = Path::new(PLOTS).join(name.plot_file_name());
        let path = dir.join(&relative);
        fs::create_dir_all(dir.join(PLOTS))
            .and_then(|()| create_new_with(&path, svg.as_bytes(), FileMode::STD))
            .map_err(|e| OutputError::io("write", &path, e))?;
        plots.push(Some(relative.display().to_string()));
    }
    let markdown = dir.join(MARKDOWN);
    let text = markdown::markdown(report, &plots)
        .map_err(|e| OutputError::io("write", &markdown, io::Error::other(e)))?;
    create_new_with(&markdown, text.as_bytes(), FileMode::STD)
        .map_err(|e| OutputError::io("write", &markdown, e))?;
    Ok(Written { asserts, markdown })
}

/// Writes `asserts.csv` of `judgements` into `dir`, and returns it.
fn write_asserts(dir: &Path, judgements: &[Judgement<'_>]) -> Result<PathBuf, OutputError> {
    let path = dir.join(ASSERTS);
    let io_error = |e| OutputError::io("write", &path, e);
    let columns = columns::<AssertRecord<String>>()?;
    let file = File::create_new(&path).map_err(io_error)?;
    let mut csv = csv::WriterBuilder::new()
        .has_headers(false)
        .from_writer(file);
    let csv_error = |e: csv::Error| OutputError::io("write", &path, io::Error::other(e));
    csv.write_record(columns).map_err(csv_error)?;
    for record in records(judgements) {
        csv.serialize(record).map_err(csv_error)?;
    }
    csv.flush().map_err(io_error)?;
    Ok(path)
}

/// The rows of `asserts.csv` of `judgements`: one for each threshold of each assert, in order.
fn records<'a>(judgements: &'a [Judgement<'a>]) -> impl Iterator<Item = AssertRecord<&'a str>> {
    judgements.iter().flat_map(|judgement| {
        judgement
            .verdicts()
            .iter()
            .map(move |&(threshold, verdict)| AssertRecord {
                assert: judgement.assert().name().as_str(),
                metric: judgement.assert().metric().kind().into(),
                threshold: threshold.to_string(),
                value: verdict.value().map(|value| value.to_string()),
                samples: judgement.count(),
                verdict: verdict.kind(),
                reason: verdict.reason(threshold).to_string(),
            })
    })
}

/// Writes the asserts' verdicts into `out` as the command line says them: a line per threshold,
/// then how many asserts held. `ending` is how the run ended, which bounds its samples.
///
/// # Errors
/// [`fmt::Error`] if `out` refuses the text.
pub fn write_summary(
    out: &mut impl fmt::Write,
    judgements: &[Judgement<'_>],
    ending: RunEnding,
) -> fmt::Result {
    if judgements.is_empty() {
        return writeln!(out, "no asserts");
    }
    writeln!(out, "asserts ({ending}):")?;
    let width = judgements
        .iter()
        .map(|j| j.assert().name().as_str().len())
        .max()
        .unwrap_or_default();
    for judgement in judgements {
        for &(threshold, verdict) in judgement.verdicts() {
            writeln!(
                out,
                "  {:<7}  {:<width$}  {}  ({} samples)",
                verdict_label(verdict),
                judgement.assert().name().as_str(),
                verdict.reason(threshold),
                judgement.count(),
            )?;
        }
    }
    let held = judgements.iter().filter(|j| j.passed()).count();
    writeln!(out, "{held} of {} asserts held", judgements.len())
}

/// A verdict as the report says it: its [kind](Verdict::kind), in capitals unless it passed, so a
/// threshold that did not hold stands out: `pass`, `FAIL`, `NO DATA`.
fn verdict_label(verdict: Verdict) -> Cow<'static, str> {
    match verdict {
        Verdict::Pass { .. } => Cow::Borrowed(verdict.kind()),
        Verdict::Fail { .. } | Verdict::NoData => {
            Cow::Owned(verdict.kind().to_uppercase().replace('-', " "))
        }
    }
}

#[cfg(test)]
mod tests;
