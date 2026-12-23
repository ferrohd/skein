// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skein-sim`, the simulator's command line (08 §2). `check` validates a scenario and prints the
//! nodes of a run, and their links with `--links`; `run` runs it on simhost (ADR-093); `clean`
//! removes what a killed run left.

use std::error::Error;
use std::fmt::{self, Write as _};
use std::future::Future;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};
use jiff::Timestamp;
use skein_common::config::BandVerdict;
use skein_sim::link::{CUT_SNR, LinkTable, Outcome};
use skein_sim::output::{OutputError, RunDir};
use skein_sim::scenario::{
    ImageConfig, ImageConfigError, LoadError, NodeCount, Run, Scenario, SizeError, Trajectory,
};
use skein_sim::testbed::MediumLeftover;
use skein_sim::testbed::session::{self, Ending, Paths, RunError};
use tokio::signal::unix::{SignalKind, signal};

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
        /// Also print every link: the SNR over 20 MHz per band and direction (ADR-101).
        #[arg(long, requires = "node_config")]
        links: bool,
        /// The time of `--links`, seconds from the start of the run: where the nodes' tracks put
        /// them then (ADR-103).
        #[arg(long, requires = "links", value_name = "SECONDS", value_parser = seconds, default_value = "0")]
        at: Duration,
    },
    /// Runs a scenario on simhost: runs every node's own checks with the node system's
    /// configuration, starts wmediumd, builds the testbed and boots the node containers, holds it
    /// for the scenario's duration or until SIGINT or SIGTERM while its flows run, then removes it;
    /// fails if wmediumd stops first. One run at a time. What the run measured goes into its
    /// directory (ADR-110).
    Run {
        /// The scenario file.
        scenario: PathBuf,
        /// The run's size; the scenario's `node_count` by default.
        #[arg(long)]
        nodes: Option<NodeCount>,
        /// The run's directory, which must not hold anything; by default
        /// /var/lib/skein-sim/runs/<scenario>/<UTC start>.
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
    },
    /// Removes what an earlier run left on simhost: the node containers, the network namespaces and
    /// the wmediumd of a run that was killed.
    Clean,
}

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Check {
            scenario,
            nodes,
            node_config,
            links,
            at,
        } => Report::from_args(node_config.as_deref(), links, at)
            .and_then(|report| check(&scenario, nodes, &report)),
        Command::Run {
            scenario,
            nodes,
            out,
        } => run(&scenario, nodes, out),
        Command::Clean => clean(),
    };
    match result {
        Ok(report) => print(&report),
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

/// Writes `report` to stdout. A reader that stops early (`skein-sim check … | head`) ends the
/// output, not the command: Rust ignores SIGPIPE, so a closed pipe is an error here, which
/// `print!` would turn into a panic.
fn print(report: &str) -> ExitCode {
    match io::stdout().lock().write_all(report.as_bytes()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("skein-sim: writing the report: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Why a command failed.
#[derive(Debug)]
enum Failure {
    /// The scenario file: its display has every problem at its place.
    Load(LoadError),
    /// Anything else, printed with its causes.
    Other(Box<dyn Error>),
}

impl From<LoadError> for Failure {
    fn from(error: LoadError) -> Self {
        Self::Load(error)
    }
}

/// The errors a command passes on with `?`, each by name: no catch-all, so a scenario error can
/// only become [`Failure::Load`].
macro_rules! other_failures {
    ($($error:ty),* $(,)?) => {
        $(impl From<$error> for Failure {
            fn from(error: $error) -> Self {
                Self::Other(error.into())
            }
        })*
    };
}

other_failures!(
    SizeError,
    ImageConfigError,
    OutputError,
    io::Error,
    fmt::Error,
    String,
    Box<dyn Error>,
);

/// What `check` prints after the run's header: the arguments, read once.
#[derive(Debug)]
enum Report {
    /// Each node with its trajectory.
    Nodes,
    /// Each node with what its bands would do with an image's configuration.
    Verdicts(ImageConfig),
    /// The verdicts, then every link at a time of the run.
    Links {
        /// The image's configuration.
        image: ImageConfig,
        /// The time, from the start of the run.
        at: Duration,
    },
}

impl Report {
    /// The report `--node-config`, `--links` and `--at` ask for.
    fn from_args(node_config: Option<&Path>, links: bool, at: Duration) -> Result<Self, Failure> {
        match (node_config, links) {
            (None, false) => Ok(Self::Nodes),
            // clap refuses it first (`requires`).
            (None, true) => Err("--links needs --node-config".to_owned().into()),
            (Some(dir), false) => Ok(Self::Verdicts(ImageConfig::load(dir)?)),
            (Some(dir), true) => Ok(Self::Links {
                image: ImageConfig::load(dir)?,
                at,
            }),
        }
    }
}

/// A time on the command line: seconds, 0 or more.
fn seconds(text: &str) -> Result<Duration, String> {
    text.parse::<f64>()
        .ok()
        .and_then(|s| Duration::try_from_secs_f64(s).ok())
        .ok_or_else(|| format!("{text:?} is not a number of seconds, 0 or more"))
}

/// The report of `check`: the scenario, then one line per node of the run as `report` asks, then
/// the run's events and flows.
fn check(path: &Path, nodes: Option<NodeCount>, report: &Report) -> Result<String, Failure> {
    let scenario = Scenario::load(path)?;
    let run = sized(&scenario, nodes)?;
    if let Report::Links { at, .. } = report
        && *at > run.duration()
    {
        return Err(format!(
            "--at {} s is after the end of the run ({} s)",
            at.as_secs_f64(),
            run.duration().as_secs_f64()
        )
        .into());
    }
    let mut out = String::new();
    writeln!(
        out,
        "{}: {} nodes, {} s, seed {}",
        run.name(),
        run.nodes().len(),
        run.duration().as_secs_f64(),
        run.seed()
    )?;
    match report {
        Report::Nodes => {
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
        Report::Verdicts(image) => write_with_verdicts(&mut out, &run, image)?,
        Report::Links { image, at } => {
            write_with_verdicts(&mut out, &run, image)?;
            write_links(&mut out, &run, *at, &LinkTable::at(&run, image, *at))?;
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
    Ok(out)
}

/// `run`: the scenario's run on simhost, measured into its directory, `out` or the default one;
/// the report says how it ended and where its measurements are.
fn run(path: &Path, nodes: Option<NodeCount>, out: Option<PathBuf>) -> Result<String, Failure> {
    let scenario = Scenario::load(path)?;
    let run = sized(&scenario, nodes)?;
    log_to_stderr();
    let paths = Paths::simhost();
    let plan = session::prepare(&run, &paths).map_err(|e| run_failure(&e))?;
    let out = out.unwrap_or_else(|| RunDir::default_path(run.name(), Timestamp::now()));
    let dir = RunDir::create(out, path, &run)?;
    tracing::info!(dir = %dir.path().display(), "the run's directory");
    let ended = runtime()?.block_on(async {
        // Before the testbed is built, so a signal during setup ends the hold at once instead of
        // killing the process with the testbed up.
        let stop = stop_signal()?;
        Ok::<_, io::Error>(session::run(&plan, &paths, run.duration(), stop, dir.clone()).await)
    })?;
    let recorded = match &ended {
        Ok(Ending::Elapsed) => "elapsed",
        Ok(Ending::Stopped) => "stopped",
        Err(error) => error.kind(),
    };
    if let Err(error) = dir.record_end(recorded) {
        let source: &(dyn Error + 'static) = &error;
        tracing::warn!(error = source, "the run's ending is not recorded");
    }
    let ending = match ended.map_err(|e| run_failure(&e))? {
        Ending::Elapsed => "the scenario's duration elapsed",
        Ending::Stopped => "stopped",
    };
    Ok(format!(
        "{}: {ending}; testbed removed; measured in {}\n",
        run.name(),
        dir.path().display()
    ))
}

/// The run of the size asked for, else of the scenario's default size.
fn sized(scenario: &Scenario, nodes: Option<NodeCount>) -> Result<Run, SizeError> {
    nodes.map_or_else(|| Ok(scenario.default_run()), |n| scenario.run_of(n))
}

/// `clean`: removes an earlier run's leftovers and lists them.
fn clean() -> Result<String, Failure> {
    log_to_stderr();
    let removed = runtime()?
        .block_on(session::clean(&Paths::simhost()))
        .map_err(|e| run_failure(&e))?;
    let mut out = String::new();
    for node in removed.containers {
        writeln!(out, "removed the container of node {node}")?;
    }
    for netns in removed.namespaces {
        writeln!(out, "removed network namespace {netns}")?;
    }
    match removed.medium {
        MediumLeftover::Nothing => {}
        MediumLeftover::Running => writeln!(out, "stopped wmediumd and removed its configuration")?,
        MediumLeftover::Configuration => writeln!(out, "removed wmediumd's configuration")?,
    }
    Ok(out)
}

/// The runtime of `run` and `clean`: one thread is enough for a few netlink sockets.
fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
}

/// Completes on the first SIGINT or SIGTERM after it is made.
fn stop_signal() -> io::Result<impl Future<Output = ()>> {
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

fn log_to_stderr() {
    tracing_subscriber::fmt()
        .with_writer(io::stderr)
        .with_max_level(tracing::Level::INFO)
        .init();
}

/// A run's failure with each step that failed, one per line.
fn run_failure(error: &RunError) -> Failure {
    let mut text = chain(error);
    let undone: Vec<&dyn Error> = match error {
        RunError::Setup(failed) => failed
            .rollback
            .iter()
            .map(|e| -> &dyn Error { e })
            .collect(),
        RunError::Teardown(failed)
        | RunError::MediumStopped {
            teardown: Some(failed),
        }
        | RunError::Play {
            teardown: Some(failed),
            ..
        } => failed.0.iter().map(|e| -> &dyn Error { e }).collect(),
        RunError::Clean(skein_sim::testbed::CleanFailed::Remove(failures)) => {
            failures.iter().map(|e| -> &dyn Error { e }).collect()
        }
        RunError::NodeSystem(_)
        | RunError::Image(_)
        | RunError::NodeConfig { .. }
        | RunError::Random(_)
        | RunError::Lock(_)
        | RunError::Connect(_)
        | RunError::EventLog(_)
        | RunError::Airtime(_)
        | RunError::Clean(_)
        | RunError::MediumStopped { teardown: None }
        | RunError::Play { teardown: None, .. } => Vec::new(),
    };
    for failure in undone {
        text.push_str("\n  also failed: ");
        text.push_str(&chain(failure));
    }
    Failure::Other(text.into())
}

/// One line per node with what each band would do. A node that could not read its `node.toml` is
/// an error; a band it would take down is reported, since a scenario may test exactly that.
fn write_with_verdicts(
    out: &mut String,
    run: &Run,
    image: &ImageConfig,
) -> Result<(), Box<dyn Error>> {
    for (id, node, assessment) in run.assess(image) {
        if let Err(error) = assessment.config() {
            return Err(format!("node {id}: {}", chain(error)).into());
        }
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

/// Every link at `at`, one direction per line.
fn write_links(
    out: &mut String,
    run: &Run,
    at: Duration,
    table: &LinkTable,
) -> Result<(), Box<dyn Error>> {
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
                    impairment.attenuation.map(|a| format!("degraded by {a}")),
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
            "route {}: {:.2} km at {} from {} s, ends at {:.1} s, at {}",
            route.file().display(),
            route.length().get() / 1000.0,
            route.speed(),
            route.offset().as_secs_f64(),
            route.track().end().as_secs_f64(),
            route.height()
        ),
        Trajectory::RandomWaypoint { start, model } => format!(
            "random waypoint from {start} in {}, {}–{} km/h, pauses {}–{} s",
            model.area,
            model.speed.low().get(),
            model.speed.high().get(),
            model.pause.low().as_secs_f64(),
            model.pause.high().as_secs_f64()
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
