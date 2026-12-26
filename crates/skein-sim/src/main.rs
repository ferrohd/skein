// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skein-sim`, the simulator's command line (08 §2). `check` validates a scenario and prints the
//! nodes of a run, and their links with `--links`; `run` runs it on simhost (ADR-093) and judges
//! its asserts; `assess` judges an earlier run's asserts again; `clean` removes what a killed run
//! left.
//!
//! The exit status (ADR-127): 0 if every assert held (or there are none), 1 if one did not, 2 if
//! the command failed.

use std::error::Error;
use std::fmt::{self, Write as _};
use std::future::Future;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context as _, anyhow};
use clap::{Parser, Subcommand};
use jiff::Timestamp;
use skein_common::config::BandVerdict;
use skein_sim::output::report;
use skein_sim::output::{Ended, OutputError, RunDir, RunEnding};
use skein_sim::provenance::{self, Fact, System};
use skein_sim::testbed::session::{self, Ending, Paths, RunError};
use skein_sim::testbed::{CleanFailed, MediumLeftover, ReadError, RemovalFailed, measured};
use skein_sim_model::link::{CUT_SNR, LinkTable, Outcome};
use skein_sim_model::scenario::{
    Assert, ImageConfig, ImageConfigError, LoadError, NodeCount, NodeCountError, Run, Scenario,
    SizeError, Trajectory,
};
use skein_sim_model::verdict::{self, Misfit, VerdictError};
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
    /// directory (ADR-110); its asserts are judged by it, into the directory's `report/`
    /// (ADR-127).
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
    /// Judges the asserts of an earlier run that ended again, by what it measured: its scenario's,
    /// or another scenario's of the same nodes and flows.
    Assess {
        /// The run's directory.
        run: PathBuf,
        /// The report's directory, which must not hold anything; by default the run's `report/`.
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
        /// Judge this scenario's asserts instead: its nodes and its flows (names and kinds) must
        /// be the run's.
        #[arg(long, value_name = "FILE")]
        scenario: Option<PathBuf>,
    },
    /// Removes what an earlier run left on simhost: the node containers, the network namespaces and
    /// the wmediumd of a run that was killed.
    Clean,
}

/// The exit status when an assert did not hold (ADR-127).
const BROKEN: u8 = 1;
/// The exit status when the command failed (ADR-127).
const FAILED: u8 = 2;

fn main() -> ExitCode {
    let result = match Cli::parse().command {
        Command::Check {
            scenario,
            nodes,
            node_config,
            links,
            at,
        } => Report::from_args(node_config.as_deref(), links, at)
            .and_then(|report| check(&scenario, nodes, &report))
            .map(Done::held),
        Command::Run {
            scenario,
            nodes,
            out,
        } => run(&scenario, nodes, out),
        Command::Assess { run, out, scenario } => assess(run, out, scenario.as_deref()),
        Command::Clean => clean().map(Done::held),
    };
    match result {
        Ok(done) => match print(&done.report) {
            Ok(()) => done.verdicts.status(),
            Err(e) => {
                eprintln!("skein-sim: writing the report: {e}");
                ExitCode::from(FAILED)
            }
        },
        Err(Failure::Load(error)) => {
            // Its display already has every problem at its position; its causes would repeat them.
            eprintln!("{error}");
            ExitCode::from(FAILED)
        }
        Err(Failure::Run(error)) => {
            let also = also_failed(&error);
            eprintln!("skein-sim: {:#}{also}", anyhow::Error::new(error));
            ExitCode::from(FAILED)
        }
        Err(Failure::Other(error)) => {
            eprintln!("skein-sim: {error:#}");
            ExitCode::from(FAILED)
        }
    }
}

/// What a command that did its work prints, and how the asserts it judged fared.
#[derive(Debug)]
struct Done {
    report: String,
    verdicts: Verdicts,
}

impl Done {
    /// `report`, of a command that judges no asserts.
    const fn held(report: String) -> Self {
        Self {
            report,
            verdicts: Verdicts::Held,
        }
    }
}

/// How a command's asserts fared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdicts {
    /// Every assert held, or there were none.
    Held,
    /// An assert did not hold: it failed, or had no samples.
    Broken,
}

impl Verdicts {
    /// The exit status that says it.
    fn status(self) -> ExitCode {
        match self {
            Self::Held => ExitCode::SUCCESS,
            Self::Broken => ExitCode::from(BROKEN),
        }
    }
}

/// Writes `report` to stdout. A reader that stops early (`skein-sim check … | head`) ends the
/// output, not the command: Rust ignores SIGPIPE, so a closed pipe is an error here, which
/// `print!` would turn into a panic.
fn print(report: &str) -> io::Result<()> {
    match io::stdout().lock().write_all(report.as_bytes()) {
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        written => written,
    }
}

/// Why a command failed.
#[derive(Debug)]
enum Failure {
    /// The scenario file: its display has every problem at its place.
    Load(LoadError),
    /// A run or a clean on simhost: printed with its causes, then each removal step that also
    /// failed, one per line.
    Run(RunError),
    /// Anything else, printed with its causes.
    Other(anyhow::Error),
}

impl From<LoadError> for Failure {
    fn from(error: LoadError) -> Self {
        Self::Load(error)
    }
}

impl From<RunError> for Failure {
    fn from(error: RunError) -> Self {
        Self::Run(error)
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
    ReadError,
    VerdictError,
    NodeCountError,
    io::Error,
    fmt::Error,
    anyhow::Error,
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
            (None, true) => Err(anyhow!("--links needs --node-config").into()),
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
        return Err(anyhow!(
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
    if !run.asserts().is_empty() {
        writeln!(out, "asserts:")?;
        for assert in run.asserts() {
            writeln!(out, "  {assert}")?;
        }
    }
    Ok(out)
}

/// `run`: the scenario's run on simhost, measured into its directory, `out` or the default one,
/// then its asserts judged into the directory's `report/`; the report says how it ended, where its
/// measurements are, and each assert's verdicts.
fn run(path: &Path, nodes: Option<NodeCount>, out: Option<PathBuf>) -> Result<Done, Failure> {
    let scenario = Scenario::load(path)?;
    let run = sized(&scenario, nodes)?;
    log_to_stderr();
    let paths = Paths::simhost();
    let plan = session::prepare(&run, &paths)?;
    let out = out.unwrap_or_else(|| RunDir::default_path(run.name(), Timestamp::now()));
    let dir = RunDir::create(out, &scenario, &run)?;
    tracing::info!(dir = %dir.path().display(), "the run's directory");
    let runtime = runtime()?;
    let provenance = runtime.block_on(provenance::read(&System));
    for (fact, value) in provenance.facts() {
        if let Fact::Unknown(why) = value {
            tracing::warn!(%fact, why, "not in the run's provenance");
        }
    }
    dir.record_provenance(&provenance)?;
    let ended = runtime.block_on(async {
        // Before the testbed is built, so a signal during setup ends the hold at once instead of
        // killing the process with the testbed up.
        let stop = stop_signal()?;
        Ok::<_, io::Error>(session::run(&plan, &paths, run.duration(), stop, dir.clone()).await)
    })?;
    let recorded = match &ended {
        Ok(Ending::Elapsed) => RunEnding::Elapsed,
        Ok(Ending::Stopped { after }) => RunEnding::Stopped { after: *after },
        Err(error) => RunEnding::Failed(error.kind()),
    };
    if let Err(error) = dir.record_end(recorded) {
        let source: &(dyn Error + 'static) = &error;
        tracing::warn!(error = source, "the run's ending is not recorded");
    }
    // The first line says how the run ended, as it did before the asserts; their summary says when.
    let (end, how, ending) = match ended? {
        Ending::Elapsed => (run.duration(), "the scenario's duration elapsed", elapsed()),
        Ending::Stopped { after } => (after, "stopped", stopped(after)),
    };
    let mut report = format!(
        "{}: {how}; testbed removed; measured in {}\n",
        run.name(),
        dir.path().display()
    );
    let verdicts = judge(
        &mut report,
        &dir,
        &run,
        run.asserts(),
        (end, &ending),
        &dir.report(),
    )?;
    Ok(Done { report, verdicts })
}

/// How a run whose duration elapsed ended.
fn elapsed() -> String {
    "the scenario's duration elapsed".to_owned()
}

/// How a run stopped `after` its t = 0 ended: its asserts have no samples after it.
fn stopped(after: Duration) -> String {
    format!("stopped at {} s: no samples after it", after.as_secs_f64())
}

/// `assess`: the asserts of the run in `dir`, or of the scenario at `other`, judged again by what
/// it measured, into `out`, by default the run's `report/`.
fn assess(dir: PathBuf, out: Option<PathBuf>, other: Option<&Path>) -> Result<Done, Failure> {
    let dir = RunDir::open(dir)?;
    let recorded = dir.recorded()?;
    let run = rebuilt(&Scenario::load(&dir.scenario())?, recorded.nodes)?;
    let (end, ending) = match recorded.ending {
        Some(Ended::Elapsed) => (run.duration(), elapsed()),
        Some(Ended::Stopped { after }) => (after, stopped(after)),
        Some(Ended::Failed(kind)) => {
            return Err(anyhow!("the run failed ({kind}): its measurements judge nothing").into());
        }
        None => {
            return Err(anyhow!("the run has not ended: it still runs, or it was killed").into());
        }
    };
    let edited = match other {
        Some(path) => {
            let edited = rebuilt(&Scenario::load(path)?, recorded.nodes)?;
            verdict::fits(&run, &edited).map_err(|misfit: Misfit| {
                anyhow::Error::new(misfit).context(format!(
                    "{} cannot judge the run in {}",
                    path.display(),
                    dir.path().display()
                ))
            })?;
            Some(edited)
        }
        None => None,
    };
    let asserts = edited.as_ref().map_or(run.asserts(), Run::asserts);
    let out = out.unwrap_or_else(|| dir.report());
    let mut report = format!("{}: {ending}\n", run.name());
    let verdicts = judge(&mut report, &dir, &run, asserts, (end, &ending), &out)?;
    Ok(Done { report, verdicts })
}

/// The run of `scenario` with `nodes` nodes, as a run's `run.toml` records its size.
fn rebuilt(scenario: &Scenario, nodes: u8) -> Result<Run, Failure> {
    if scenario.is_scalable() {
        return Ok(scenario.run_of(NodeCount::try_from(i64::from(nodes))?)?);
    }
    let run = scenario.default_run();
    if run.nodes().len() == usize::from(nodes) {
        Ok(run)
    } else {
        Err(anyhow!(
            "the run had {nodes} nodes, and its scenario has {}: not the run's scenario",
            run.nodes().len()
        )
        .into())
    }
}

/// Judges `asserts` by what `run`, whose directory is `dir`, measured until `end` (its ending
/// says how it ended), writes the report into `out`, and the verdicts into `text`, with where the
/// report is.
fn judge(
    text: &mut String,
    dir: &RunDir,
    run: &Run,
    asserts: &[Assert],
    (end, ending): (Duration, &str),
    out: &Path,
) -> Result<Verdicts, Failure> {
    let recorded = dir.recorded()?;
    let measured = measured::read(dir, run, asserts, end)?;
    let judgements = verdict::judge(run, asserts, &measured)?;
    let written = report::write(
        out,
        &report::Report {
            run,
            recorded: &recorded,
            ending,
            judgements: &judgements,
            events: &measured.events,
        },
    )?;
    report::write_summary(text, &judgements, ending)?;
    writeln!(text, "verdicts in {}", written.asserts.display())?;
    writeln!(text, "report in {}", written.markdown.display())?;
    Ok(if judgements.iter().all(verdict::Judgement::passed) {
        Verdicts::Held
    } else {
        Verdicts::Broken
    })
}

/// The run of the size asked for, else of the scenario's default size.
fn sized(scenario: &Scenario, nodes: Option<NodeCount>) -> Result<Run, SizeError> {
    nodes.map_or_else(|| Ok(scenario.default_run()), |n| scenario.run_of(n))
}

/// `clean`: removes an earlier run's leftovers and lists them.
fn clean() -> Result<String, Failure> {
    log_to_stderr();
    let removed = runtime()?.block_on(session::clean(&Paths::simhost()))?;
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

/// The removal steps that also failed in a run's failure, one line each with its causes, as `{:#}`
/// prints an error: they are the failure's fields, not its causes, so they are borrowed from it.
fn also_failed(error: &RunError) -> String {
    let undone: &[RemovalFailed] = match error {
        RunError::Setup(failed) => &failed.rollback,
        RunError::Teardown(failed)
        | RunError::MediumStopped {
            teardown: Some(failed),
        }
        | RunError::Play {
            teardown: Some(failed),
            ..
        } => failed.0.as_slice(),
        RunError::Clean(CleanFailed::Remove(failures)) => failures.as_slice(),
        RunError::NodeSystem(_)
        | RunError::Image(_)
        | RunError::NodeConfig { .. }
        | RunError::Random(_)
        | RunError::Lock(_)
        | RunError::Connect(_)
        | RunError::EventLog(_)
        | RunError::Airtime(_)
        | RunError::Clean(CleanFailed::ListContainers(_) | CleanFailed::ListNamespaces(_))
        | RunError::MediumStopped { teardown: None }
        | RunError::Play { teardown: None, .. } => &[],
    };
    let mut text = String::new();
    for failure in undone {
        text.push_str("\n  also failed");
        for cause in anyhow::Chain::new(failure) {
            text.push_str(": ");
            text.push_str(&cause.to_string());
        }
    }
    text
}

/// One line per node with what each band would do. A node that could not read its `node.toml` is
/// an error; a band it would take down is reported, since a scenario may test exactly that.
fn write_with_verdicts(out: &mut String, run: &Run, image: &ImageConfig) -> anyhow::Result<()> {
    for (id, node, assessment) in run.assess(image) {
        let config = assessment
            .into_config()
            .with_context(|| format!("node {id}"))?;
        writeln!(
            out,
            "{:>3}  {:<14}  mesh24 {:<30}  mesh5 {:<30}  {}",
            id.get(),
            node.origin().to_string(),
            verdict(config.mesh24()),
            verdict(config.mesh5()),
            describe(node.trajectory())
        )?;
    }
    Ok(())
}

/// Every link at `at`, one direction per line.
fn write_links(out: &mut String, run: &Run, at: Duration, table: &LinkTable) -> anyhow::Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_well_formed() {
        use clap::CommandFactory as _;
        Cli::command().debug_assert();
    }

    #[test]
    fn a_failed_teardown_prints_its_count_then_each_failed_step_with_its_cause() {
        use skein_common::non_empty::NonEmpty;
        use skein_common::testing::node_id;
        use skein_sim::testbed::{PortError, Removal, TeardownFailed};

        let failed = |step| RemovalFailed {
            step,
            source: PortError::NoReply,
        };
        let mut steps = NonEmpty::new(failed(Removal::Detach(node_id(4))));
        steps.push(failed(Removal::Radios));
        steps.push(failed(Removal::Medium));
        let error = RunError::Teardown(TeardownFailed(steps));
        let also = also_failed(&error);
        assert_eq!(
            format!("{:#}{also}", anyhow::Error::new(error)),
            "removing the testbed: 3 step(s) of removing the testbed failed\n  \
             also failed: taking node 4's interfaces out of their masters: \
             the kernel did not reply\n  \
             also failed: destroying the radios: the kernel did not reply\n  \
             also failed: stopping the medium (wmediumd): the kernel did not reply"
        );
        assert_eq!(
            also_failed(&RunError::MediumStopped { teardown: None }),
            "",
            "nothing else failed"
        );
    }
}
