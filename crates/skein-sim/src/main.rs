// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `skein-sim`, the simulator's command line (08 §2). `check` validates a scenario and prints the
//! nodes of a run, and their links with `--links`; `run` runs it on simhost (ADR-093) and judges
//! its asserts; `assess` judges an earlier run's asserts again; `compare` compares runs of a
//! comparison file's variants (ADR-173); `clean` removes what a killed run left.
//!
//! The exit status (ADR-127, ADR-173): 0 if every assert or comparison held (or there are none), 1
//! if one did not (a comparison that is inconclusive or has no data included), 2 if the command
//! failed.

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::future::Future;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::anyhow;
use clap::{Parser, Subcommand};
use jiff::Timestamp;
use skein_common::error::ErrorChain;
use skein_sim::as_dyn_error;
use skein_sim::output::comparison::{self, ComparedRun, ComparisonReport};
use skein_sim::output::report;
use skein_sim::output::{OutputError, RebuildError, RunDir, RunEnding, Unjudgeable, rebuilt};
use skein_sim::provenance::{self, Fact, System};
use skein_sim::testbed::session::{self, Paths, RunError};
use skein_sim::testbed::{CleanFailed, MediumLeftover, ReadError, RemovalFailed, measured};
use skein_sim_model::check::{self, CheckError, Listing};
use skein_sim_model::comparison::{
    Compare, CompareJudgement, Comparisons, ComparisonsLoadError, RunValues,
};
use skein_sim_model::scenario::{
    Assert, ImageConfig, ImageConfigError, LoadError, NodeCount, NodeCountError, Run, Scenario,
    SizeError,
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
    /// Compares runs of a comparison file's variants (ADR-173): each run is put in the variant of
    /// its scenario, and each comparison judges the variant's runs against each baseline's, paired
    /// by seed; the report goes into its own directory.
    Compare {
        /// The comparison file.
        comparisons: PathBuf,
        /// The runs' directories, each of a run that ended.
        #[arg(required = true)]
        runs: Vec<PathBuf>,
        /// The report's directory, which must not hold anything; by default
        /// /var/lib/skein-sim/comparisons/<name>/<UTC time>.
        #[arg(long, value_name = "DIR")]
        out: Option<PathBuf>,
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
    #[expect(
        clippy::disallowed_methods,
        reason = "the command's start in UTC, which names the default directories of run and compare; \
                  read once, here (ADR-175)"
    )]
    let now = Timestamp::now();
    let result = match Cli::parse().command {
        Command::Check {
            scenario,
            nodes,
            node_config,
            links,
            at,
        } => listing(node_config.as_deref(), links, at)
            .and_then(|listing| check(&scenario, nodes, &listing))
            .map(Done::held),
        Command::Run {
            scenario,
            nodes,
            out,
        } => run(&scenario, nodes, out, now),
        Command::Assess { run, out, scenario } => assess(run, out, scenario.as_deref()),
        Command::Compare {
            comparisons,
            runs,
            out,
        } => compare(&comparisons, runs, out, now),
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
        Err(Failure::Comparisons(error)) => {
            // As a scenario's: every problem at its position, a variant's scenario's at theirs.
            eprintln!("{error}");
            ExitCode::from(FAILED)
        }
        Err(Failure::Run(error)) => {
            let also = also_failed(&error);
            eprintln!("skein-sim: {}{also}", ErrorChain(&error));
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

/// How a command's asserts or comparisons fared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdicts {
    /// Every assert or comparison held, or there were none.
    Held,
    /// An assert did not hold: it failed, or had no samples; or a comparison did not: it failed,
    /// was inconclusive, or had no data.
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
    /// The comparison file: its display has every problem at its place.
    Comparisons(ComparisonsLoadError),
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

impl From<ComparisonsLoadError> for Failure {
    fn from(error: ComparisonsLoadError) -> Self {
        Self::Comparisons(error)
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
    RebuildError,
    Unjudgeable,
    SizeError,
    ImageConfigError,
    CheckError,
    OutputError,
    ReadError,
    VerdictError,
    NodeCountError,
    io::Error,
    fmt::Error,
    anyhow::Error,
);

/// What `check` lists of the nodes as `--node-config`, `--links` and `--at` ask, read once.
fn listing(node_config: Option<&Path>, links: bool, at: Duration) -> Result<Listing, Failure> {
    match (node_config, links) {
        (None, false) => Ok(Listing::Nodes),
        // clap refuses it first (`requires`).
        (None, true) => Err(anyhow!("--links needs --node-config").into()),
        (Some(dir), false) => Ok(Listing::Verdicts(ImageConfig::load(dir)?)),
        (Some(dir), true) => Ok(Listing::Links {
            image: ImageConfig::load(dir)?,
            at,
        }),
    }
}

/// A time on the command line: seconds, 0 or more.
fn seconds(text: &str) -> Result<Duration, String> {
    text.parse::<f64>()
        .ok()
        .and_then(|s| Duration::try_from_secs_f64(s).ok())
        .ok_or_else(|| format!("{text:?} is not a number of seconds, 0 or more"))
}

/// `check`: the scenario's run of the size asked for, printed as `listing` asks
/// ([`check::printout`]).
fn check(path: &Path, nodes: Option<NodeCount>, listing: &Listing) -> Result<String, Failure> {
    let scenario = Scenario::load(path)?;
    let run = sized(&scenario, nodes)?;
    if let Listing::Links { at, .. } = listing
        && *at > run.duration()
    {
        return Err(anyhow!(
            "--at {} s is after the end of the run ({} s)",
            at.as_secs_f64(),
            run.duration().as_secs_f64()
        )
        .into());
    }
    Ok(check::printout(&run, listing)?)
}

/// `run`: the scenario's run on simhost, measured into its directory, `out` or the default one of
/// a run that starts at `now`, then its asserts judged into the directory's `report/`; the report
/// says how it ended, where its measurements are, and each assert's verdicts.
fn run(
    path: &Path,
    nodes: Option<NodeCount>,
    out: Option<PathBuf>,
    now: Timestamp,
) -> Result<Done, Failure> {
    let scenario = Scenario::load(path)?;
    let run = sized(&scenario, nodes)?;
    log_to_stderr();
    let paths = Paths::simhost();
    let plan = session::prepare(&run, &paths)?;
    let out = out.unwrap_or_else(|| RunDir::default_path(run.name(), now));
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
    if let Err(error) = dir.record_end(ended.as_ref().copied().map_err(RunError::kind)) {
        tracing::warn!(
            error = as_dyn_error(&error),
            "the run's ending is not recorded"
        );
    }
    let ending = ended?;
    // The first line says how the run ended, as it did before the asserts; their summary says when.
    let how = match ending {
        RunEnding::Elapsed => "the scenario's duration elapsed",
        RunEnding::Stopped { .. } => "stopped",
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
        ending,
        &dir.report(),
    )?;
    Ok(Done { report, verdicts })
}

/// `assess`: the asserts of the run in `dir`, or of the scenario at `other`, judged again by what
/// it measured, into `out`, by default the run's `report/`.
fn assess(dir: PathBuf, out: Option<PathBuf>, other: Option<&Path>) -> Result<Done, Failure> {
    let dir = RunDir::open(dir)?;
    let recorded = dir.recorded()?;
    let run = rebuilt(&Scenario::load(&dir.scenario())?, recorded.nodes)?;
    let ending = recorded.judgeable()?;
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
    let verdicts = judge(&mut report, &dir, &run, asserts, ending, &out)?;
    Ok(Done { report, verdicts })
}

/// `compare`: the runs in `dirs`, each put in the variant of its scenario, compared as the
/// comparison file at `path` says, into `out`, by default a directory of its own, named by `now`.
fn compare(
    path: &Path,
    dirs: Vec<PathBuf>,
    out: Option<PathBuf>,
    now: Timestamp,
) -> Result<Done, Failure> {
    let comparisons = Comparisons::load(path)?;
    let mut runs = Vec::new();
    let mut seen = BTreeSet::new();
    for dir in dirs {
        let run = compared(&comparisons, dir)?;
        if !seen.insert((run.variant.clone(), run.seed)) {
            return Err(anyhow!(
                "{} is a second run of variant {} with seed {}: a seed pairs one run of each variant",
                run.dir.display(),
                run.variant,
                run.seed
            )
            .into());
        }
        runs.push(run);
    }
    let judgements: Vec<CompareJudgement<'_>> = comparisons
        .compares()
        .iter()
        .enumerate()
        .map(|(index, compare)| {
            let mut values = RunValues::new();
            for run in &runs {
                let value = run.values.get(index).copied().flatten();
                values
                    .entry(run.variant.clone())
                    .or_default()
                    .insert(run.seed, value);
            }
            compare.judge(&values)
        })
        .collect();
    let out = out.unwrap_or_else(|| comparison::default_path(comparisons.name(), now));
    let report = ComparisonReport {
        comparisons: &comparisons,
        runs: &runs,
        judgements: &judgements,
    };
    let written = comparison::write(&out, &report)?;
    let mut text = format!("{}: {} runs compared\n", comparisons.name(), runs.len());
    comparison::write_summary(&mut text, &report)?;
    writeln!(text, "verdicts in {}", written.compares.display())?;
    writeln!(text, "report in {}", written.markdown.display())?;
    let verdicts = if judgements.iter().all(CompareJudgement::held) {
        Verdicts::Held
    } else {
        Verdicts::Broken
    };
    Ok(Done {
        report: text,
        verdicts,
    })
}

/// The run in `dir`, put in the variant of its scenario: one that ended, whose nodes and flows are
/// its variant's, with each comparison's value of it and how its own asserts fared.
fn compared(comparisons: &Comparisons, dir: PathBuf) -> Result<ComparedRun, Failure> {
    let dir = RunDir::open(dir)?;
    let recorded = dir.recorded()?;
    let run = rebuilt(&Scenario::load(&dir.scenario())?, recorded.nodes)?;
    let ending = recorded.judgeable()?;
    let in_dir = || format!("the run in {}", dir.path().display());
    let (variant, of) = comparisons.variant_of(run.name()).ok_or_else(|| {
        anyhow!(
            "{}: its scenario {} is no variant's in {}",
            in_dir(),
            run.name(),
            comparisons.name()
        )
    })?;
    let expected = rebuilt(of.scenario(), recorded.nodes)?;
    verdict::fits(&run, &expected).map_err(|misfit: Misfit| {
        anyhow::Error::new(misfit).context(format!(
            "{} cannot be compared as a run of variant {variant}",
            in_dir()
        ))
    })?;
    let metrics = comparisons
        .compares()
        .iter()
        .map(Compare::metric)
        .chain(run.asserts().iter().map(Assert::metric));
    let measured = measured::read_for(&dir, &run, metrics, ending.end(run.duration()))?;
    let values = comparisons
        .compares()
        .iter()
        .map(|compare| {
            verdict::sampled(compare.metric(), compare.window(), &run, &measured)
                .map(|(_, samples)| samples.aggregate(compare.aggregation()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let judgements = verdict::judge(&run, run.asserts(), &measured)?;
    let held = judgements.iter().filter(|j| j.passed()).count();
    Ok(ComparedRun {
        dir: dir.path().to_owned(),
        variant: variant.clone(),
        seed: run.seed(),
        nodes: run.nodes().len(),
        ending,
        recorded,
        values,
        asserts: (held, judgements.len()),
    })
}

/// Judges `asserts` by what `run`, whose directory is `dir`, measured until its `ending`, writes
/// the report into `out`, and the verdicts into `text`, with where the report is.
fn judge(
    text: &mut String,
    dir: &RunDir,
    run: &Run,
    asserts: &[Assert],
    ending: RunEnding,
    out: &Path,
) -> Result<Verdicts, Failure> {
    let recorded = dir.recorded()?;
    let measured = measured::read(dir, run, asserts, ending.end(run.duration()))?;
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

/// The removal steps that also failed in a run's failure, one line each with its causes
/// ([`ErrorChain`]): they are the failure's fields, not its causes, so they are borrowed from it.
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
        text.push_str("\n  also failed: ");
        text.push_str(&ErrorChain(failure).to_string());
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
            format!("{}{also}", ErrorChain(&error)),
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
