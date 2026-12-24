// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's report (ADR-127): its directory, `report/` in the run's by default, holds
//! `asserts.csv`, a row for each threshold of each assert,
//! `assert,metric,threshold,value,samples,verdict,reason`: the aggregation of the samples
//! (empty without any), how many samples there were, `pass`, `fail` or `no-data`, and why.
//! [`write_summary`] says the same on the command line.

use std::fmt;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use skein_sim_model::verdict::{Judgement, Verdict};

use super::OutputError;

/// The asserts' verdicts, in the report's directory.
const ASSERTS: &str = "asserts.csv";
/// Its columns: [`AssertRecord`]'s fields.
const COLUMNS: [&str; 7] = [
    "assert",
    "metric",
    "threshold",
    "value",
    "samples",
    "verdict",
    "reason",
];

/// A row of `asserts.csv`.
#[derive(Debug, Serialize)]
struct AssertRecord<'a> {
    assert: &'a str,
    metric: &'static str,
    threshold: String,
    /// As the reason writes it: the shortest text that reads back as the number, `inf` for an
    /// infinite one.
    value: Option<String>,
    samples: u64,
    verdict: &'static str,
    reason: String,
}

/// Writes the report of `judgements` into `dir`, which is made, and must not hold anything:
/// a report never writes over another's. Returns the file of the verdicts.
///
/// # Errors
/// [`OutputError::NotEmpty`] if `dir` holds anything; [`OutputError::Io`] if it cannot be
/// written.
pub fn write(dir: &Path, judgements: &[Judgement<'_>]) -> Result<PathBuf, OutputError> {
    match fs::read_dir(dir) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(OutputError::NotEmpty(dir.to_owned()));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(source) => return Err(OutputError::io("read", dir, source)),
    }
    fs::create_dir_all(dir).map_err(|e| OutputError::io("create", dir, e))?;
    let path = dir.join(ASSERTS);
    let io_error = |e| OutputError::io("write", &path, e);
    let file = File::create_new(&path).map_err(io_error)?;
    let mut csv = csv::WriterBuilder::new()
        .has_headers(false)
        .from_writer(file);
    let csv_error = |e: csv::Error| OutputError::io("write", &path, io::Error::other(e));
    csv.write_record(COLUMNS).map_err(csv_error)?;
    for judgement in judgements {
        for &(threshold, verdict) in &judgement.verdicts {
            csv.serialize(AssertRecord {
                assert: judgement.assert.name().as_str(),
                metric: judgement.assert.metric().kind().into(),
                threshold: threshold.to_string(),
                value: verdict.value().map(|value| value.to_string()),
                samples: judgement.samples,
                verdict: verdict.kind(),
                reason: verdict.reason(threshold).to_string(),
            })
            .map_err(csv_error)?;
        }
    }
    csv.flush().map_err(io_error)?;
    Ok(path)
}

/// Writes the asserts' verdicts into `out` as the command line says them: a line per threshold,
/// then how many asserts held. `ending` says how the run ended, which bounds its samples.
///
/// # Errors
/// [`fmt::Error`] if `out` refuses the text.
pub fn write_summary(
    out: &mut impl fmt::Write,
    judgements: &[Judgement<'_>],
    ending: &str,
) -> fmt::Result {
    if judgements.is_empty() {
        return writeln!(out, "no asserts");
    }
    writeln!(out, "asserts ({ending}):")?;
    let width = judgements
        .iter()
        .map(|j| j.assert.name().as_str().len())
        .max()
        .unwrap_or_default();
    for judgement in judgements {
        for &(threshold, verdict) in &judgement.verdicts {
            let label = match verdict {
                Verdict::Pass { .. } => "pass",
                Verdict::Fail { .. } => "FAIL",
                Verdict::NoData => "NO DATA",
            };
            writeln!(
                out,
                "  {label:<7}  {:<width$}  {}  ({} samples)",
                judgement.assert.name().as_str(),
                verdict.reason(threshold),
                judgement.samples,
            )?;
        }
    }
    let held = judgements.iter().filter(|j| j.passed()).count();
    writeln!(out, "{held} of {} asserts held", judgements.len())
}

#[cfg(test)]
mod tests;
