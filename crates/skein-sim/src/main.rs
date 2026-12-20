// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skein-sim`, the simulator's command line (08 §2). `check` validates a scenario and prints the
//! nodes of a run.

use std::error::Error;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use skein_common::config::BandVerdict;
use skein_sim::scenario::{ImageConfig, LoadError, NodeCount, Run, Scenario, Trajectory};

#[derive(Debug, Parser)]
#[command(version, about = "The Skein simulator (08 §2)")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Checks a scenario and prints the nodes of a run.
    Check {
        /// The scenario file.
        scenario: PathBuf,
        /// The run's size; the scenario's `node_count` by default.
        #[arg(long)]
        nodes: Option<NodeCount>,
        /// A node image's `/etc/skein` (`defaults.toml`, `profiles.json`): also run each node's
        /// own checks and print what its bands would do.
        #[arg(long, value_name = "DIR")]
        node_config: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Check {
            scenario,
            nodes,
            node_config,
        } => check(&scenario, nodes, node_config.as_deref()),
    };
    match result {
        Ok(report) => {
            print!("{report}");
            ExitCode::SUCCESS
        }
        Err(Failure::Load(error)) => {
            // Its display already has every problem at its position; its causes would repeat them.
            eprintln!("{error}");
            ExitCode::FAILURE
        }
        Err(Failure::Other(error)) => {
            eprintln!("skein-sim: {}", chain(error.as_ref()));
            ExitCode::FAILURE
        }
    }
}

/// Why a command failed.
enum Failure {
    /// The scenario file.
    Load(LoadError),
    /// Anything else.
    Other(Box<dyn Error>),
}

impl<E: Into<Box<dyn Error>>> From<E> for Failure {
    fn from(error: E) -> Self {
        Self::Other(error.into())
    }
}

/// The report of `check`: the scenario, then one line per node of the run.
fn check(
    path: &Path,
    nodes: Option<NodeCount>,
    node_config: Option<&Path>,
) -> Result<String, Failure> {
    let scenario = Scenario::load(path).map_err(Failure::Load)?;
    let run = scenario.expand(nodes)?;
    let image = node_config.map(ImageConfig::load).transpose()?;
    let mut out = String::new();
    writeln!(
        out,
        "{}: {} nodes, {} s, seed {}",
        run.name(),
        run.nodes().len(),
        run.duration().as_secs_f64(),
        run.seed()
    )?;
    match image {
        None => {
            for (id, node) in run.nodes() {
                writeln!(
                    out,
                    "{:>3}  {:<14}  {}",
                    id.get(),
                    node.origin().to_string(),
                    describe(node.trajectory())
                )?;
            }
        }
        Some(image) => write_with_verdicts(&mut out, &run, &image)?,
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
    Ok(out)
}

/// One line per node with what each band would do. A node that could not read its `node.toml` is
/// an error; a band it would take down is reported, since a scenario may test exactly that.
fn write_with_verdicts(
    out: &mut String,
    run: &Run,
    image: &ImageConfig,
) -> Result<(), Box<dyn Error>> {
    for (id, assessment) in run.assess(image) {
        if let Err(error) = assessment.config() {
            return Err(format!("node {id}: {}", chain(error)).into());
        }
        let node = &run.nodes()[&id];
        writeln!(
            out,
            "{:>3}  {:<14}  mesh24 {:<30}  mesh5 {:<30}  {}",
            id.get(),
            node.origin().to_string(),
            verdict(&assessment.mesh24()),
            verdict(&assessment.mesh5()),
            describe(node.trajectory())
        )?;
    }
    Ok(())
}

fn verdict<P>(verdict: &BandVerdict<P>) -> String {
    match verdict {
        BandVerdict::Run(_) => "run".to_owned(),
        BandVerdict::Down(reason) => format!("down ({})", reason.kind()),
    }
}

fn describe(trajectory: &Trajectory) -> String {
    match trajectory {
        Trajectory::Static(position) => format!("static {position}"),
        Trajectory::Route(route) => format!(
            "route {} at {} from {} s",
            route.file().display(),
            route.speed(),
            route.offset().as_secs_f64()
        ),
    }
}

/// An error and its causes: "error: cause: cause".
fn chain(error: &(dyn Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut cause = error.source();
    while let Some(c) = cause {
        text.push_str(": ");
        text.push_str(&c.to_string());
        cause = c.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_well_formed() {
        use clap::CommandFactory as _;
        Cli::command().debug_assert();
    }
}
