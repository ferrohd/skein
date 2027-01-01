// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What `skein-sim check` prints of a run (08 §2), [`printout`]: its name, size, duration and
//! seed; a line per node with where it comes from and how it moves, and, as [`Listing`] asks,
//! what its bands would do with a node image's configuration and every link at a time of the run;
//! then the group members its tables name, each with its node in this run (ADR-195), and the run's
//! events, flows and asserts.

use std::fmt::{self, Write as _};
use std::time::Duration;

use skein_common::identity::NodeId;
use skein_config::ConfigError;
use thiserror::Error;

use crate::link::{CUT_SNR, LinkImpairment, LinkTable, Outcome};
use crate::scenario::{ImageConfig, Run};

/// What the printout says of the nodes besides how they move.
#[derive(Debug)]
pub enum Listing {
    /// Nothing more.
    Nodes,
    /// What each node's bands would do with an image's configuration.
    Verdicts(ImageConfig),
    /// The verdicts, then every link at a time of the run.
    Links {
        /// The image's configuration.
        image: ImageConfig,
        /// The time, from the start of the run.
        at: Duration,
    },
}

/// The printout of `run`: the run, then one line per node as `listing` asks, then the group members
/// its tables name and the run's events, flows and asserts.
///
/// # Errors
/// [`CheckError::NodeConfig`] if `listing` has an image's configuration that a node cannot read.
pub fn printout(run: &Run, listing: &Listing) -> Result<String, CheckError> {
    let mut out = String::new();
    writeln!(
        out,
        "{}: {} nodes, {} s, seed {}",
        run.name(),
        run.nodes().len(),
        run.duration().as_secs_f64(),
        run.seed()
    )?;
    match listing {
        Listing::Nodes => {
            for (id, node) in run.nodes() {
                writeln!(
                    out,
                    "{:>3}  {:<14}  {}",
                    id.get(),
                    node.origin().to_string(),
                    node.trajectory()
                )?;
            }
        }
        Listing::Verdicts(image) => write_with_verdicts(&mut out, run, image)?,
        Listing::Links { image, at } => {
            write_with_verdicts(&mut out, run, image)?;
            write_links(&mut out, run, *at, &LinkTable::at(run, image, *at))?;
        }
    }
    if !run.named().is_empty() {
        writeln!(out, "targets:")?;
        for (target, node) in run.named() {
            writeln!(out, "  {target}: node {node}")?;
        }
    }
    if !run.events().is_empty() {
        writeln!(out, "events:")?;
        for event in run.events() {
            writeln!(out, "  {event}")?;
        }
    }
    if !run.traffic().is_empty() {
        writeln!(out, "traffic:")?;
        for flow in run.traffic() {
            writeln!(out, "  {flow}")?;
        }
    }
    if !run.asserts().is_empty() {
        writeln!(out, "asserts:")?;
        for assert in run.asserts() {
            writeln!(out, "  {assert}")?;
        }
    }
    Ok(out)
}

/// One line per node with what each band would do. A node that could not read its `node.toml` is
/// an error; a band it would take down is reported, since a scenario may test exactly that.
fn write_with_verdicts(out: &mut String, run: &Run, image: &ImageConfig) -> Result<(), CheckError> {
    for (id, node, assessment) in run.assess(image) {
        let config = assessment
            .into_config()
            .map_err(|source| CheckError::NodeConfig { node: id, source })?;
        writeln!(
            out,
            "{:>3}  {:<14}  mesh24 {:<30}  mesh5 {:<30}  {}",
            id.get(),
            node.origin().to_string(),
            config.mesh24().label(),
            config.mesh5().label(),
            node.trajectory()
        )?;
    }
    Ok(())
}

/// Every link at `at`, one direction per line.
fn write_links(out: &mut String, run: &Run, at: Duration, table: &LinkTable) -> fmt::Result {
    writeln!(
        out,
        "links at t = {} s (SNR over 20 MHz; shadowing from seed {}; no card limit, as without \
         radios; the events in force then):",
        at.as_secs_f64(),
        run.seed()
    )?;
    for node in &table.unreadable {
        writeln!(out, "  node {node} cannot read its configuration: no links")?;
    }
    for row in &table.rows {
        let outcome = match row.outcome {
            Outcome::Budget(budget) => {
                let mut text = format!(
                    "{:>12}  {:>6}",
                    budget.received().to_string(),
                    budget.snr().to_string()
                );
                let impairment = budget.impairment();
                let events: Vec<String> = [
                    impairment.link.map(|link| match link {
                        LinkImpairment::Degraded(a) => format!("degraded by {a}"),
                        LinkImpairment::Gray => "gray".to_owned(),
                    }),
                    impairment.interference.map(|i| format!("jammed at {i}")),
                ]
                .into_iter()
                .flatten()
                .collect();
                if !events.is_empty() {
                    write!(text, "  ({})", events.join(", "))?;
                }
                text
            }
            Outcome::Cut => format!("cut: {CUT_SNR}"),
            Outcome::TxPowerAtRunTime => "TX power: the card's limit, known at run time".to_owned(),
            Outcome::OtherChannel => "another channel: no link".to_owned(),
            Outcome::NotFinite => "no finite budget: inputs at the edge of f64".to_owned(),
        };
        writeln!(
            out,
            "  {:<6}  {:>3} -> {:<3}  {outcome}",
            row.band.to_string(),
            row.from.get(),
            row.to.get()
        )?;
    }
    Ok(())
}

/// Why a run cannot be printed.
#[derive(Debug, Error)]
pub enum CheckError {
    /// A node cannot read its configuration with the image's.
    #[error("node {node}")]
    NodeConfig {
        /// The node.
        node: NodeId,
        /// Why.
        #[source]
        source: ConfigError,
    },
    /// A value's display failed, which none does.
    #[error("writing the printout")]
    Write(#[from] fmt::Error),
}

#[cfg(test)]
mod tests;
