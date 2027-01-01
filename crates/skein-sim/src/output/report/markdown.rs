// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run's report as Markdown (ADR-135), `report.md`, as GitHub renders it: how many asserts held;
//! the run and what it ran on; each threshold's verdict; the events as played; then each assert
//! with its verdicts' reasons and its plot.

use std::fmt::{self, Write as _};

use skein_sim_model::records::PlayedEvent;
use skein_sim_model::scenario::Acted;
use skein_sim_model::verdict::{Judgement, Verdict};

use super::{Report, verdict_label};
use crate::provenance::{Fact, FactName};

/// `report` as Markdown, with each judgement's plot, if it has one: its path from the report.
///
/// # Errors
/// [`fmt::Error`] only if a value's `Display` fails, which none does.
pub(super) fn markdown(
    report: &Report<'_>,
    plots: &[Option<String>],
) -> Result<String, fmt::Error> {
    let mut out = String::new();
    let judgements = report.judgements;
    let name = report.run.name();
    if judgements.is_empty() {
        writeln!(out, "# {name}: no asserts")?;
    } else {
        let held = judgements.iter().filter(|j| j.passed()).count();
        writeln!(out, "# {name}: {held} of {} asserts held", judgements.len())?;
    }
    write_run(&mut out, report)?;
    write_provenance(&mut out, report)?;
    write_verdicts(&mut out, judgements)?;
    write_events(&mut out, report.events)?;
    if !judgements.is_empty() {
        writeln!(out, "\n## Asserts")?;
    }
    for (judgement, plot) in judgements.iter().zip(plots) {
        write_assert(&mut out, judgement, plot.as_deref())?;
    }
    Ok(out)
}

fn write_run(out: &mut String, report: &Report<'_>) -> fmt::Result {
    let run = report.run;
    writeln!(out, "\n## Run\n\n| | |\n|---|---|")?;
    writeln!(out, "| Scenario | {} |", code_cell(run.name().as_str()))?;
    writeln!(out, "| Nodes | {} |", run.nodes().len())?;
    writeln!(out, "| Seed | {} |", run.seed())?;
    writeln!(out, "| Duration | {} s |", run.duration().as_secs_f64())?;
    writeln!(out, "| Ended | {} |", cell(&report.ending.to_string()))?;
    match report.recorded.start {
        Some(start) => writeln!(out, "| t = 0 | {start} |"),
        None => writeln!(out, "| t = 0 | not recorded |"),
    }
}

fn write_provenance(out: &mut String, report: &Report<'_>) -> fmt::Result {
    writeln!(out, "\n## Provenance\n\n| | |\n|---|---|")?;
    match &report.recorded.provenance {
        Some(provenance) => {
            for (name, fact) in provenance.facts() {
                let value = match fact {
                    Fact::Known(text) => code_cell(text),
                    Fact::Unknown(why) => format!("not recorded: {}", cell(why)),
                };
                writeln!(out, "| {} | {value} |", label(name))?;
            }
        }
        None => {
            for &name in <FactName as strum::VariantArray>::VARIANTS {
                writeln!(out, "| {} | not recorded: run.toml has none |", label(name))?;
            }
        }
    }
    writeln!(
        out,
        "| skein-sim | {} |",
        code_cell(&report.recorded.skein_sim)
    )
}

/// A fact's row label.
pub(in crate::output) const fn label(name: FactName) -> &'static str {
    match name {
        FactName::Revision => "Flake revision",
        FactName::Nixos => "NixOS",
        FactName::Kernel => "Kernel",
        FactName::BatmanAdv => "batman-adv",
        FactName::FastRepair => "`fast_repair` (every node)",
    }
}

fn write_verdicts(out: &mut String, judgements: &[Judgement<'_>]) -> fmt::Result {
    writeln!(out, "\n## Verdicts\n")?;
    if judgements.is_empty() {
        return writeln!(out, "The scenario has no asserts.");
    }
    writeln!(
        out,
        "| Assert | Metric | Threshold | Value | Samples | Verdict |\n\
         |---|---|---|---|---|---|"
    )?;
    for judgement in judgements {
        let name = judgement.assert().name().as_str();
        let metric: &'static str = judgement.assert().metric().kind().into();
        for (i, &(threshold, verdict)) in judgement.verdicts().iter().enumerate() {
            let assert = if i == 0 {
                format!("[{name}](#{name})")
            } else {
                String::new()
            };
            let value = verdict
                .value()
                .map_or_else(|| "–".to_owned(), |value| value.to_string());
            writeln!(
                out,
                "| {assert} | {} | {} | {value} | {} | {} |",
                code_cell(metric),
                code_cell(&threshold.to_string()),
                judgement.count(),
                verdict_markdown(verdict, "")
            )?;
        }
    }
    Ok(())
}

/// A verdict as the report writes it ([`verdict_label`]), then `then`: one that did not pass in
/// bold.
fn verdict_markdown(verdict: Verdict, then: &str) -> String {
    let label = verdict_label(verdict);
    match verdict {
        Verdict::Pass { .. } => format!("{label}{then}"),
        Verdict::Fail { .. } | Verdict::NoData => format!("**{label}{then}**"),
    }
}

fn write_events(out: &mut String, events: &[PlayedEvent]) -> fmt::Result {
    writeln!(out, "\n## Events\n")?;
    if events.is_empty() {
        return writeln!(out, "None were played.");
    }
    writeln!(
        out,
        "| Started (s) | Event | On | Band |\n|---|---|---|---|"
    )?;
    for event in events {
        let on = match event.played.on() {
            Acted::Node(node) => format!("node {node}"),
            Acted::Link(link) => format!("link {link}"),
        };
        let band = event
            .played
            .band()
            .map_or_else(String::new, |band| code_cell(&band.to_string()));
        writeln!(
            out,
            "| {} | {} | {on} | {band} |",
            event.at.as_secs_f64(),
            code_cell(&event.played.kind().to_string())
        )?;
    }
    Ok(())
}

fn write_assert(out: &mut String, judgement: &Judgement<'_>, plot: Option<&str>) -> fmt::Result {
    let name = judgement.assert().name().as_str();
    writeln!(
        out,
        "\n### {name}\n\n{}\n",
        code(&judgement.assert().to_string())
    )?;
    for &(threshold, verdict) in judgement.verdicts() {
        writeln!(
            out,
            "- {} {}",
            verdict_markdown(verdict, ":"),
            verdict.reason(threshold)
        )?;
    }
    writeln!(
        out,
        "\n{} samples in its window, from {} s to {} s.",
        judgement.count(),
        judgement.window().start().as_secs_f64(),
        judgement.window().end().as_secs_f64()
    )?;
    match plot {
        Some(path) => writeln!(out, "\n![The plot of {name}]({path})"),
        None => Ok(()),
    }
}

/// `text` as inline code.
pub(in crate::output) fn code(text: &str) -> String {
    if text.contains('`') {
        format!("`` {text} ``")
    } else {
        format!("`{text}`")
    }
}

/// `text` as inline code in a table cell.
pub(in crate::output) fn code_cell(text: &str) -> String {
    cell(&code(text))
}

/// `text` within a table cell: its pipes escaped, which GitHub reads even in code, and its line
/// breaks spaces.
pub(in crate::output) fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}

#[cfg(test)]
mod tests;
