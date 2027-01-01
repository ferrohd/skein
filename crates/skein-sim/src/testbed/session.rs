// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run on simhost (ADR-093, ADR-096, ADR-098). `skein-sim run` first prepares the run's plan
//! without touching simhost: the node system the containers boot, every node's own checks with its
//! configuration, and the run's passphrase. Then it takes the run lock, removes what an earlier run
//! left, builds the testbed, and holds it while it plays the run (ADR-107, ADR-108), its EUDs
//! announce themselves (ADR-132) and it runs its traffic (ADR-110): for the scenario's duration,
//! until it is told to stop, until its medium stops, or until its links, an event, its traffic or
//! its metrics fail (ADR-111). Then it stops the announcements, the traffic and the metrics, whose
//! sockets are in the testbed's namespaces, closes the run's `events.csv`, and removes the
//! testbed. The hold's start is the run's t = 0 (ADR-105), which the session records in the run's
//! `run.toml`, in UTC, with how long the testbed and each container took to come up (ADR-223).
//! `skein-sim clean` removes the leftovers alone.
//!
//! Each phase of a run runs in a span of its own: `clean`, `up`, then `hold` from t = 0 until the
//! recorders stopped, the recorders' threads too, then `down`.

use std::convert::Infallible;
use std::future::{self, Future};
use std::path::PathBuf;
use std::time::Duration;

use jiff::Timestamp;
use skein_common::error::HasKind;
use skein_common::identity::NodeId;
use skein_config::ConfigError;
use skein_sim_model::scenario::{ImageConfig, ImageConfigError, Run};
use skein_systemd::{Bound, Systemd, SystemdError};
use thiserror::Error;
use tokio::runtime::Handle;
use tokio::time::Instant;
use tracing::{Instrument as _, error, info, info_span};

use super::airtime::debugfs::DebugfsKeys;
use super::airtime::{self, AirtimeError, ThreadedAirtime, WMEDIUMD_FRAMES};
use super::announce::Announcer;
use super::clock::since;
use super::containers::{ContainerPaths, NodeContainers};
use super::events::{EventLog, EventLogError, PlayError};
use super::hwsim::Genl;
use super::lifecycle::{self, CleanFailed, Leftovers, Ports, SetupFailed, TeardownFailed};
use super::links::Rtnl;
use super::lock::{LOCK_FILE, LockError, RunLock};
use super::medium::{WMEDIUMD_CONFIG, WMEDIUMD_SOCKET, Wmediumd};
use super::memory::{Cgroups, MACHINE_SLICE, MEMINFO, ThreadedMemory};
use super::metrics::ThreadedMetrics;
use super::netns::{NETNS_DIR, NetnsFiles};
use super::node_system::{NODE_SYSTEM, NodeSystem, NodeSystemError};
use super::passphrase;
use super::plan::{NodeBed, Plan};
use super::ports::{MediumWatch, PortSet};
use super::radar::{DEBUGFS, HwsimDebugfs};
use super::recorder::{Recorder, Recording as _, WorkError as _, log_unreported};
use super::traffic::{Setting, ThreadedTraffic};
use crate::as_dyn_error;
use crate::output::{RunDir, RunEnding};
use skein_netlink::NetlinkError;

/// Where a run keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// The run lock.
    pub lock: PathBuf,
    /// The named network namespaces.
    pub netns: PathBuf,
    /// wmediumd's configuration.
    pub wmediumd_config: PathBuf,
    /// wmediumd's wserver socket.
    pub wmediumd_socket: PathBuf,
    /// The link to the node system.
    pub node_system: PathBuf,
    /// The containers' files.
    pub containers: ContainerPaths,
    /// Where debugfs is mounted, with hwsim's radar triggers and mac80211's keys.
    pub debugfs: PathBuf,
    /// The socket wmediumd sends its frame records to.
    pub wmediumd_frames: PathBuf,
    /// The slice of the containers' cgroups, which hold their memory.
    pub machine_slice: PathBuf,
    /// simhost's memory.
    pub meminfo: PathBuf,
}

impl Paths {
    /// simhost's: `LOCK_FILE`, `NETNS_DIR`, `WMEDIUMD_CONFIG`, `WMEDIUMD_SOCKET`, `NODE_SYSTEM`,
    /// `ContainerPaths::simhost`, `DEBUGFS`, `WMEDIUMD_FRAMES`, `MACHINE_SLICE` and `MEMINFO`.
    #[must_use]
    pub fn simhost() -> Self {
        Self {
            lock: PathBuf::from(LOCK_FILE),
            netns: PathBuf::from(NETNS_DIR),
            wmediumd_config: PathBuf::from(WMEDIUMD_CONFIG),
            wmediumd_socket: PathBuf::from(WMEDIUMD_SOCKET),
            node_system: PathBuf::from(NODE_SYSTEM),
            containers: ContainerPaths::simhost(),
            debugfs: PathBuf::from(DEBUGFS),
            wmediumd_frames: PathBuf::from(WMEDIUMD_FRAMES),
            machine_slice: PathBuf::from(MACHINE_SLICE),
            meminfo: PathBuf::from(MEMINFO),
        }
    }
}

/// The plan of `run` on simhost, made without changing anything there: its nodes boot the node
/// system `paths.node_system` links to, with a new passphrase. Every node's own checks (05 §4) run
/// first with that system's configuration, as the node runs them when it boots; what each band
/// would do is logged. The run's passphrase is valid by its type, so the checks assume it
/// ([`Run::assess`]).
///
/// # Errors
/// [`RunError::NodeSystem`] if there is no usable node system, [`RunError::Image`] if its
/// configuration cannot be read, [`RunError::NodeConfig`] for the first node, in ID order, that
/// cannot read its configuration, [`RunError::Random`] if the OS has no random bytes.
pub fn prepare(run: &Run, paths: &Paths) -> Result<Plan, RunError> {
    let system = NodeSystem::resolve(&paths.node_system)?;
    let image = ImageConfig::load(&system.config_dir())?;
    for (node, _, assessment) in run.assess(&image) {
        info!(
            %node,
            mesh24 = %assessment.mesh24().kind(),
            mesh5 = %assessment.mesh5().kind(),
            "node checks"
        );
        assessment
            .into_config()
            .map_err(|source| RunError::NodeConfig { node, source })?;
    }
    let passphrase = passphrase::generate(getrandom::fill).map_err(RunError::Random)?;
    Ok(Plan::of(run, system, passphrase, &image))
}

/// How a hold ended.
#[derive(Debug)]
pub(crate) enum Held {
    /// As a run ends: [`RunEnding`].
    Ended(RunEnding),
    /// The medium stopped: hwsim then gives every radio a perfect medium, so the run cannot go on.
    MediumStopped,
    /// A link's update or an event failed: the testbed no longer plays the run.
    PlayFailed(PlayError),
}

/// Holds until `duration` after `start`, the run's t = 0, while `play` keeps the medium's links
/// following the nodes and does the run's events, until `stop` completes, the medium stops, or an
/// update or an event fails. A stop that came before the hold (a signal during setup, kept by its
/// handler) ends it at once.
pub(crate) async fn hold(
    start: Instant,
    duration: Duration,
    stop: impl Future<Output = ()>,
    medium: &MediumWatch,
    play: impl Future<Output = Result<Infallible, PlayError>>,
) -> Held {
    // From t = 0, not from the hold's first poll, which the recorders' start delays (ADR-105
    // item 4).
    let elapsed = async {
        match start.checked_add(duration) {
            Some(end) => tokio::time::sleep_until(end).await,
            // Beyond any instant: it never elapses.
            None => future::pending().await,
        }
    };
    tokio::select! {
        biased;
        () = stop => Held::Ended(RunEnding::Stopped {
            after: since(start),
        }),
        () = medium.stopped() => Held::MediumStopped,
        failed = play => match failed {
            Err(e) => Held::PlayFailed(e),
            Ok(never) => match never {},
        },
        () = elapsed => Held::Ended(RunEnding::Elapsed),
    }
}

/// simhost's ports: hwsim and nl80211 over generic netlink, the namespace files, rtnetlink,
/// wmediumd and the containers through systemd, and hwsim's debugfs.
#[derive(Debug)]
pub(crate) enum Simhost {}

impl PortSet for Simhost {
    type Radios = Genl;
    type Namespaces = NetnsFiles;
    type Links = Rtnl;
    type Medium = Wmediumd<Systemd>;
    type Containers = NodeContainers<Systemd>;
    type Radar = HwsimDebugfs;
}

/// What a session writes of a run itself, beside its recorders: the run's t = 0 into `dir`'s
/// `run.toml`, in UTC by `wall_clock`, which it reads as it takes t = 0, and the events as played
/// into `events`.
#[derive(Debug)]
pub(crate) struct RunFiles {
    dir: RunDir,
    wall_clock: fn() -> Timestamp,
    events: EventLog,
}

/// The wall clock now, in UTC.
#[expect(
    clippy::disallowed_methods,
    reason = "the run's t = 0 in UTC, which run.toml records and tokio's clock cannot give; read \
              once, as drive takes t = 0 (ADR-175)"
)]
fn utc_now() -> Timestamp {
    Timestamp::now()
}

/// Builds `plan` with `ports` under the run's `lock`, records the run's t = 0 into `files`, holds
/// it while `recorder` records it and the events go into `files`, then stops the recorder, closes
/// the events' log and removes the testbed.
///
/// # Errors
/// [`RunError::Setup`] if it cannot be built (what was built is removed), [`RunError::MediumStopped`]
/// if the medium stopped during the hold, [`RunError::Play`] if the run's t = 0 cannot be recorded,
/// or a link's update, an event, the recorder or the log failed, [`RunError::Teardown`] if it
/// cannot all be removed.
pub(crate) async fn drive<P: PortSet, T: Recorder>(
    lock: &mut RunLock,
    plan: &Plan,
    ports: Ports<P>,
    mut recorder: T,
    files: RunFiles,
    duration: Duration,
    stop: impl Future<Output = ()>,
) -> Result<RunEnding, RunError> {
    let RunFiles {
        dir,
        wall_clock,
        events: mut log,
    } = files;
    let (mut up, script) = lifecycle::up(lock, plan, ports).await?;
    // t = 0 of the run: its duration, the nodes' movement, its events, its flows and its metrics
    // count from here, and its record says when it was.
    let start = Instant::now();
    let start_utc = wall_clock();
    let holding = info_span!("hold");
    // Started in the hold's span, the recorders' threads too, which a start may spawn at once.
    let started = async {
        dir.record_start(start_utc, up.setup())
            .map_err(PlayError::Start)?;
        recorder.start(start, &up.entrances()).await
    }
    .instrument(holding.clone())
    .await;
    let mut recording = match started {
        Ok(recording) => recording,
        Err(error) => {
            error!(
                error = as_dyn_error(&error),
                kind = error.kind(),
                "the run cannot start recording; removing the testbed"
            );
            let removed = up.down().await;
            return Err(RunError::Play {
                source: Box::new(error),
                teardown: removed.err(),
            });
        }
    };
    let held = {
        let (medium, played) = up.hold_from(script, start, &mut log);
        let played = async {
            tokio::select! {
                failed = played => failed,
                failed = recording.failed() => Err(failed),
            }
        };
        hold(start, duration, stop, medium, played)
            .instrument(holding.clone())
            .await
    };
    // Before the testbed goes: the recorders' sockets are in its namespaces.
    let stopped = async { stopped_and_closed(recording.stop().await, log.close()) }
        .instrument(holding)
        .await;
    match &held {
        Held::MediumStopped => error!("the medium stopped during the run; removing the testbed"),
        Held::PlayFailed(e) => error!(
            error = as_dyn_error(e),
            kind = e.kind(),
            "the run cannot go on; removing the testbed"
        ),
        Held::Ended(ending) => info!(?ending, "removing the testbed"),
    }
    let removed = up.down().await;
    match (held, stopped, removed) {
        (Held::MediumStopped, stopped, removed) => {
            log_unreported(stopped, ALSO_FAILED);
            Err(RunError::MediumStopped {
                teardown: removed.err(),
            })
        }
        (Held::PlayFailed(source), stopped, removed) => {
            log_unreported(stopped, ALSO_FAILED);
            Err(RunError::Play {
                source: Box::new(source),
                teardown: removed.err(),
            })
        }
        (Held::Ended(_), Err(error), removed) => Err(RunError::Play {
            source: Box::new(error),
            teardown: removed.err(),
        }),
        (Held::Ended(_), Ok(()), Err(failed)) => Err(RunError::Teardown(failed)),
        (Held::Ended(ending), Ok(()), Ok(())) => Ok(ending),
    }
}

/// How the recorder stopped and the log closed: the recorder's failure first, the log's if it
/// alone failed.
fn stopped_and_closed(
    stopped: Result<(), PlayError>,
    closed: Result<(), EventLogError>,
) -> Result<(), PlayError> {
    match (stopped, closed) {
        (stopped, Ok(())) => stopped,
        (Ok(()), Err(e)) => Err(PlayError::EventLog(e)),
        (Err(e), Err(also)) => {
            log_unreported(Err(PlayError::EventLog(also)), ALSO_FAILED);
            Err(e)
        }
    }
}

/// What the log says of the recorder's or the log's failure on stopping when the run failed first,
/// which its error reports.
const ALSO_FAILED: &str = "the recorder or the event log failed too when stopped";

/// Runs `plan` on simhost for `duration`: the lock, the leftovers of an earlier run, then `drive`
/// with the kernel's and systemd's ports, the plan's flows (`ThreadedTraffic`), its nodes' metrics
/// (`ThreadedMetrics`) and its containers' and simhost's memory (`ThreadedMemory`) each on a
/// thread of their own, which write what they measure into `dir`, as the run's t = 0 goes into its
/// `run.toml` and the events into its `events.csv`, while its EUDs announce themselves
/// (`Announcer`, ADR-132).
///
/// # Errors
/// [`RunError`]: the lock is held, leftovers cannot be removed, a connection cannot be opened, or
/// `drive` fails.
pub async fn run(
    plan: &Plan,
    paths: &Paths,
    duration: Duration,
    stop: impl Future<Output = ()>,
    dir: RunDir,
) -> Result<RunEnding, RunError> {
    let rates = plan.links().basic_rates();
    let basic = airtime::basic_rates(rates.map(|(node, band, mbps)| (node, band, mbps.as_slice())))
        .map_err(RunError::Airtime)?;
    let keys = DebugfsKeys::new(&paths.debugfs);
    let airtime = ThreadedAirtime::new(&paths.wmediumd_frames, dir.clone(), basic, keys);
    let mut lock = RunLock::acquire(&paths.lock)?;
    let systemd = connect().await?;
    let mut namespaces = NetnsFiles::new(&paths.netns);
    let mut medium = wmediumd(systemd.clone(), paths);
    let containers = NodeContainers::new(systemd, paths.containers.clone(), &paths.netns);
    lifecycle::clean(&mut lock, &containers, &mut namespaces, &mut medium).await?;
    let ports = Ports::<Simhost> {
        radios: Genl::new(Handle::current()),
        namespaces,
        links: Rtnl::connect(&Handle::current()).map_err(|e| RunError::Connect(e.into()))?,
        medium,
        containers,
        radar: HwsimDebugfs::new(&paths.debugfs),
    };
    let log = EventLog::start(&dir.events()).map_err(RunError::EventLog)?;
    let nodes: Vec<NodeId> = plan.nodes().iter().map(NodeBed::id).collect();
    let memory = ThreadedMemory::new(
        nodes.clone(),
        dir.clone(),
        Cgroups::new(&paths.machine_slice, &paths.meminfo),
    );
    let metrics = ThreadedMetrics::new(nodes, dir.clone());
    let setting = Setting::new(
        duration,
        plan.seed(),
        plan.nodes()
            .iter()
            .map(|node| (node.id(), node.eud().map(|eud| eud.igmp))),
    );
    let traffic = ThreadedTraffic::new(plan.flows(), &setting, dir.clone());
    let euds = plan.nodes().iter().filter_map(NodeBed::eud_link).collect();
    let announcer = Announcer::new(euds);
    let files = RunFiles {
        dir,
        wall_clock: utc_now,
        events: log,
    };
    drive(
        &mut lock,
        plan,
        ports,
        (announcer, (((traffic, metrics), memory), airtime)),
        files,
        duration,
        stop,
    )
    .await
}

/// Removes what an earlier run left, under the run lock.
///
/// # Errors
/// [`RunError::Lock`] if a run is active, [`RunError::Connect`] if systemd cannot be reached,
/// [`RunError::Clean`] if leftovers cannot be removed.
pub async fn clean(paths: &Paths) -> Result<Leftovers, RunError> {
    let mut lock = RunLock::acquire(&paths.lock)?;
    let systemd = connect().await?;
    let mut medium = wmediumd(systemd.clone(), paths);
    let containers = NodeContainers::new(systemd, paths.containers.clone(), &paths.netns);
    let mut namespaces = NetnsFiles::new(&paths.netns);
    Ok(lifecycle::clean(&mut lock, &containers, &mut namespaces, &mut medium).await?)
}

/// A connection to systemd, which every unit of a run shares. It waits as `systemctl` does, so the
/// units' own timeouts bound its jobs (ADR-199): skein-sim has no watchdog to stay below.
async fn connect() -> Result<Systemd, RunError> {
    Systemd::connect(Bound::AsSystemctl)
        .await
        .map_err(|e| RunError::Connect(ConnectError::Systemd(Box::new(e))))
}

/// simhost's wmediumd, through `systemd`.
fn wmediumd(systemd: Systemd, paths: &Paths) -> Wmediumd<Systemd> {
    Wmediumd::new(systemd, &paths.wmediumd_config, &paths.wmediumd_socket)
}

/// Why a run failed.
#[derive(Debug, Error)]
pub enum RunError {
    /// There is no node system the containers can boot.
    #[error("the node system")]
    NodeSystem(#[from] NodeSystemError),
    /// The node system's configuration cannot be read.
    #[error("the node system's configuration")]
    Image(#[from] ImageConfigError),
    /// A node cannot read its configuration with the node system's: both its bands would stay
    /// down (ADR-076).
    #[error("node {node} cannot read its configuration")]
    NodeConfig {
        /// The node.
        node: NodeId,
        /// Why.
        #[source]
        source: ConfigError,
    },
    /// The OS gave no random bytes for the run's passphrase.
    #[error("making the run's passphrase")]
    Random(#[source] getrandom::Error),
    /// The run lock could not be taken.
    #[error(transparent)]
    Lock(#[from] LockError),
    /// An earlier run's leftovers could not be removed.
    #[error("removing what an earlier run left")]
    Clean(#[from] CleanFailed),
    /// A connection to the kernel or to systemd could not be opened.
    #[error("connecting to the kernel or systemd")]
    Connect(#[source] ConnectError),
    /// The run's `events.csv` could not be made.
    #[error("making the run's events file")]
    EventLog(#[source] EventLogError),
    /// The run's airtime cannot be accounted: a node's basic rate is no 802.11 rate.
    #[error("the run's airtime")]
    Airtime(#[source] AirtimeError),
    /// The testbed could not be built.
    #[error("building the testbed")]
    Setup(#[from] SetupFailed),
    /// The medium stopped during the run; the testbed was removed, in full unless `teardown` says
    /// otherwise.
    #[error("wmediumd stopped during the run")]
    MediumStopped {
        /// The removal steps that failed, if any did.
        teardown: Option<TeardownFailed>,
    },
    /// A link's update or an event failed during the run; the testbed was removed, in full
    /// unless `teardown` says otherwise.
    #[error("the run could not go on")]
    Play {
        /// The update's or the event's failure.
        #[source]
        source: Box<PlayError>,
        /// The removal steps that failed, if any did.
        teardown: Option<TeardownFailed>,
    },
    /// The testbed could not all be removed.
    #[error("removing the testbed")]
    Teardown(#[from] TeardownFailed),
}

impl RunError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NodeSystem(e) => e.kind(),
            Self::Image(e) => e.kind().into(),
            Self::NodeConfig { source, .. } => source.kind().into(),
            Self::Random(_) => "random-failed",
            Self::Lock(e) => e.kind(),
            Self::Clean(e) => e.kind(),
            Self::Connect(_) => "connect-failed",
            Self::EventLog(e) => e.kind(),
            Self::Airtime(e) => e.kind(),
            Self::Setup(e) => e.kind(),
            Self::MediumStopped { .. } => "medium-stopped",
            Self::Play { source, .. } => source.kind(),
            Self::Teardown(e) => e.kind(),
        }
    }
}

/// What a run could not connect to before its setup.
#[derive(Debug, Error)]
pub enum ConnectError {
    /// The links port's rtnetlink socket could not be opened.
    #[error(transparent)]
    Kernel(#[from] NetlinkError),
    /// systemd could not be reached. Boxed, as
    /// [`MediumError::Systemd`](super::ports::MediumError::Systemd) is.
    #[error("systemd")]
    Systemd(#[source] Box<SystemdError>),
}

#[cfg(test)]
mod tests;
