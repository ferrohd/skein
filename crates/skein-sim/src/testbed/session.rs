// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run on simhost (ADR-093, ADR-096, ADR-098). `skein-sim run` first prepares the run's plan
//! without touching simhost: the node system the containers boot, every node's own checks with its
//! configuration, and the run's passphrase. Then it takes the run lock, removes what an earlier run
//! left, builds the testbed, and holds it while it plays the run (ADR-107, ADR-108) and runs its
//! traffic (ADR-110): for the scenario's duration, until it is told to stop, until its medium
//! stops, or until its links, an event, its traffic or its metrics fail (ADR-111). Then it stops
//! the traffic and the metrics, whose sockets are in the testbed's namespaces, closes the run's
//! `events.csv`, and removes the testbed. The hold's start is the run's t = 0 (ADR-105).
//! `skein-sim clean` removes the leftovers alone.

use std::convert::Infallible;
use std::future::{self, Future};
use std::path::PathBuf;
use std::time::Duration;

use skein_common::config::{BandVerdict, ConfigError, NodeId};
use skein_sim_model::link::LinkPlan;
use skein_sim_model::scenario::{ImageConfig, ImageConfigError, Run};
use thiserror::Error;
use tokio::time::Instant;
use tracing::{error, info};

use super::airtime::keys::DebugfsKeys;
use super::airtime::{self, AirtimeError, ThreadedAirtime, WMEDIUMD_FRAMES};
use super::containers::{ContainerPaths, NodeContainers};
use super::events::{EventLog, EventLogError, PlayError};
use super::genl::Genl;
use super::lifecycle::{self, CleanFailed, Leftovers, Ports, SetupFailed, TeardownFailed};
use super::links::Rtnl;
use super::lock::{LOCK_FILE, LockError, RunLock};
use super::medium::{WMEDIUMD_CONFIG, WMEDIUMD_SOCKET, Wmediumd};
use super::metrics::ThreadedMetrics;
use super::netns::{NETNS_DIR, NetnsFiles};
use super::node_system::{NODE_SYSTEM, NodeSystem, NodeSystemError};
use super::passphrase;
use super::plan::{NodeBed, Plan};
use super::ports::{Containers, Links, Medium, MediumWatch, Namespaces, PortError, Radar, Radios};
use super::radar::{DEBUGFS, HwsimDebugfs};
use super::recorder::{Recorder, Recording as _};
use super::systemd::Systemd;
use super::traffic::ThreadedTraffic;
use crate::output::RunDir;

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
}

impl Paths {
    /// simhost's: `LOCK_FILE`, `NETNS_DIR`, `WMEDIUMD_CONFIG`, `WMEDIUMD_SOCKET`, `NODE_SYSTEM`,
    /// `ContainerPaths::simhost`, `DEBUGFS` and `WMEDIUMD_FRAMES`.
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
        }
    }
}

/// The plan of `run` on simhost, made without changing anything there: its nodes boot the node
/// system `paths.node_system` links to, with a new passphrase. Every node's own checks (05 §4) run
/// first with that system's configuration, as the node runs them when it boots; what each band
/// would do is logged. The run's passphrase is valid by its type, so the checks take the stand-in
/// of [`Run::assess`].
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
            mesh24 = verdict(&assessment.mesh24()),
            mesh5 = verdict(&assessment.mesh5()),
            "node checks"
        );
        assessment
            .into_config()
            .map_err(|source| RunError::NodeConfig { node, source })?;
    }
    let passphrase = passphrase::generate(getrandom::fill).map_err(RunError::Random)?;
    Ok(Plan::of(
        run,
        system,
        passphrase,
        LinkPlan::new(run, &image),
    ))
}

/// What a band would do: `run`, or why it stays down.
const fn verdict<P>(verdict: &BandVerdict<P>) -> &'static str {
    match verdict {
        BandVerdict::Run(_) => "run",
        BandVerdict::Down(reason) => reason.kind(),
    }
}

/// How a run that held its testbed to the end ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// The scenario's duration elapsed.
    Elapsed,
    /// It was told to stop first.
    Stopped,
}

/// How a hold ended.
#[derive(Debug)]
pub(crate) enum Held {
    /// As a run ends: [`Ending`].
    Ended(Ending),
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
    medium: &mut MediumWatch,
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
        () = stop => Held::Ended(Ending::Stopped),
        () = medium.stopped() => Held::MediumStopped,
        failed = play => match failed {
            Err(e) => Held::PlayFailed(e),
            Ok(never) => match never {},
        },
        () = elapsed => Held::Ended(Ending::Elapsed),
    }
}

/// Builds `plan` with `ports`, holds it while `recorder` records it and the events go into `log`,
/// then stops the recorder, closes the log and removes the testbed.
///
/// # Errors
/// [`RunError::Setup`] if it cannot be built (what was built is removed), [`RunError::MediumStopped`]
/// if the medium stopped during the hold, [`RunError::Play`] if a link's update, an event, the
/// recorder or the log failed, [`RunError::Teardown`] if it cannot all be removed.
pub(crate) async fn drive<R, N, L, M, C, D, T>(
    plan: &Plan,
    ports: Ports<R, N, L, M, C, D>,
    mut recorder: T,
    mut log: EventLog,
    duration: Duration,
    stop: impl Future<Output = ()>,
) -> Result<Ending, RunError>
where
    R: Radios + Send + Sync,
    N: Namespaces + Send,
    L: Links + Send + Sync,
    M: Medium + Send,
    C: Containers + Sync,
    D: Radar + Send,
    T: Recorder,
{
    let mut up = lifecycle::up(plan, ports).await?;
    // t = 0 of the run: its duration, the nodes' movement, its events, its flows and its metrics
    // count from here.
    let start = Instant::now();
    let mut recording = match recorder.start(start).await {
        Ok(recording) => recording,
        Err(error) => {
            let source: &(dyn std::error::Error + 'static) = &error;
            error!(
                error = source,
                kind = error.kind(),
                "the recorder cannot start; removing the testbed"
            );
            let removed = up.down().await;
            return Err(RunError::Play {
                source: Box::new(error),
                teardown: removed.err(),
            });
        }
    };
    let held = {
        let (medium, played) = up.hold_from(start, &mut log);
        let played = async {
            tokio::select! {
                failed = played => failed,
                failed = recording.failed() => Err(failed),
            }
        };
        hold(start, duration, stop, medium, played).await
    };
    // Before the testbed goes: the recorders' sockets are in its namespaces.
    let stopped = stopped_and_closed(recording.stop().await, log.close().await);
    match &held {
        Held::MediumStopped => error!("the medium stopped during the run; removing the testbed"),
        Held::PlayFailed(e) => {
            let error: &(dyn std::error::Error + 'static) = e;
            error!(
                error,
                kind = e.kind(),
                "the run cannot go on; removing the testbed"
            );
        }
        Held::Ended(ending) => info!(?ending, "removing the testbed"),
    }
    let removed = up.down().await;
    match (held, stopped, removed) {
        (Held::MediumStopped, stopped, removed) => {
            log_unreported(stopped);
            Err(RunError::MediumStopped {
                teardown: removed.err(),
            })
        }
        (Held::PlayFailed(source), stopped, removed) => {
            log_unreported(stopped);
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
            log_unreported(Err(PlayError::EventLog(also)));
            Err(e)
        }
    }
}

/// Logs the recorder's or the log's failure on stopping when the run failed first, which its error
/// reports.
fn log_unreported(stopped: Result<(), PlayError>) {
    if let Err(error) = stopped {
        let source: &(dyn std::error::Error + 'static) = &error;
        error!(
            error = source,
            kind = error.kind(),
            "the recorder or the event log failed too when stopped"
        );
    }
}

/// Runs `plan` on simhost for `duration`: the lock, the leftovers of an earlier run, then `drive`
/// with the kernel's and systemd's ports, the plan's flows (`ThreadedTraffic`) and its nodes'
/// metrics (`ThreadedMetrics`) each on a thread of their own, which write what they measure into
/// `dir`, as the events go into its `events.csv`.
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
) -> Result<Ending, RunError> {
    let basic = airtime::basic_rates(plan.links().basic_rates()).map_err(RunError::Airtime)?;
    let keys = DebugfsKeys::new(&paths.debugfs);
    let airtime = ThreadedAirtime::new(&paths.wmediumd_frames, dir.clone(), basic, keys);
    let _lock = RunLock::acquire(&paths.lock)?;
    let systemd = connect().await?;
    let mut namespaces = NetnsFiles::new(&paths.netns);
    let mut medium = wmediumd(systemd.clone(), paths);
    let containers = NodeContainers::new(systemd, paths.containers.clone(), &paths.netns);
    lifecycle::clean(&containers, &mut namespaces, &mut medium).await?;
    let ports = Ports {
        radios: Genl::default(),
        namespaces,
        links: Rtnl::connect().map_err(RunError::Connect)?,
        medium,
        containers,
        radar: HwsimDebugfs::new(&paths.debugfs),
    };
    let log = EventLog::start(&dir.events()).map_err(RunError::EventLog)?;
    let nodes = plan.nodes().iter().map(NodeBed::id).collect();
    let metrics = ThreadedMetrics::new(nodes, &paths.netns, dir.clone());
    let traffic = ThreadedTraffic::new(plan.flows(), duration, &paths.netns, dir);
    drive(
        plan,
        ports,
        ((traffic, metrics), airtime),
        log,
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
    let _lock = RunLock::acquire(&paths.lock)?;
    let systemd = connect().await?;
    let mut medium = wmediumd(systemd.clone(), paths);
    let containers = NodeContainers::new(systemd, paths.containers.clone(), &paths.netns);
    Ok(lifecycle::clean(&containers, &mut NetnsFiles::new(&paths.netns), &mut medium).await?)
}

/// A connection to systemd, which every unit of a run shares.
async fn connect() -> Result<Systemd, RunError> {
    Systemd::connect()
        .await
        .map_err(|e| RunError::Connect(e.into()))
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
    Connect(#[source] PortError),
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
            Self::Image(e) => e.kind(),
            Self::NodeConfig { source, .. } => source.kind(),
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

#[cfg(test)]
mod tests {
    use std::future;

    use skein_common::config::NodeId;
    use skein_sim_model::link::CUT_SNR;
    use skein_sim_model::scenario::EudLink;
    use tokio::time::Instant;

    use skein_common::regulatory::Band;

    use super::*;
    use crate::testbed::fakes::{
        Call, Recorder, event_log, fake_recorder, image, ports, run, still,
    };
    use crate::testbed::plan::{LinkState, Netns, Radio};

    const MINUTE: Duration = Duration::from_secs(60);

    fn plan() -> Plan {
        Plan::of_nodes([(NodeId::new(3).expect("ID"), Some(EudLink::Attached))])
    }

    #[tokio::test(start_paused = true)]
    async fn the_hold_lasts_the_duration_unless_told_to_stop_and_a_stop_before_it_ends_it_at_once()
    {
        for (stop_after, ending, lasted) in [
            (None, Ending::Elapsed, MINUTE),
            (
                Some(Duration::from_secs(5)),
                Ending::Stopped,
                Duration::from_secs(5),
            ),
            (Some(Duration::ZERO), Ending::Stopped, Duration::ZERO),
        ] {
            let (_alarm, mut medium) = MediumWatch::new();
            let start = Instant::now();
            let stop = async move {
                match stop_after {
                    Some(after) => tokio::time::sleep(after).await,
                    None => future::pending().await,
                }
            };
            let held = hold(start, MINUTE, stop, &mut medium, future::pending()).await;
            assert!(
                matches!(held, Held::Ended(e) if e == ending),
                "stop after {stop_after:?}: {held:?}"
            );
            assert_eq!(start.elapsed(), lasted, "stop after {stop_after:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_hold_ends_when_the_medium_stops() {
        let (alarm, mut medium) = MediumWatch::new();
        let start = Instant::now();
        let ring = async move {
            tokio::time::sleep(Duration::from_secs(7)).await;
            alarm.ring();
            future::pending::<()>().await;
        };
        let ending = tokio::select! {
            ending = hold(start, MINUTE, future::pending(), &mut medium, future::pending()) => ending,
            () = ring => unreachable!("rings, then waits forever"),
        };
        assert!(matches!(ending, Held::MediumStopped), "{ending:?}");
        assert_eq!(start.elapsed(), Duration::from_secs(7));
    }

    #[tokio::test(start_paused = true)]
    async fn the_hold_ends_when_the_links_cannot_follow() {
        let (_alarm, mut medium) = MediumWatch::new();
        let start = Instant::now();
        let links = async {
            tokio::time::sleep(Duration::from_secs(3)).await;
            Err(PlayError::Links(PortError::Refused(std::io::Error::other(
                "refused",
            ))))
        };
        let held = hold(start, MINUTE, future::pending(), &mut medium, links).await;
        assert!(
            matches!(
                held,
                Held::PlayFailed(PlayError::Links(PortError::Refused(_)))
            ),
            "{held:?}"
        );
        assert_eq!(start.elapsed(), Duration::from_secs(3));
    }

    /// Node 1 stands still, node 9 walks around it at 30–60 km/h without pauses.
    fn walking() -> Plan {
        let run = run(
            "[[nodes]]\nid = 1\ntrajectory = { kind = \"static\", pos = [0.0, 0.0], height_m = 1.5 }\n\
             [[nodes]]\nid = 9\ntrajectory = { kind = \"random_waypoint\", pos = [50.0, 0.0], \
             height_m = 1.5, area = { min = [0.0, 0.0], max = [400.0, 400.0] }, \
             speed_kmh = [30.0, 60.0], pause_s = [0.0, 0.0] }\n",
        );
        Plan::of_run(&run, &image())
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_keeps_the_links_following_the_nodes_once_the_containers_booted() {
        let recorder = Recorder::default();
        let ended = drive(
            &walking(),
            ports(&recorder),
            fake_recorder(&recorder),
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await
        .expect("run");
        assert_eq!(ended, Ending::Elapsed);
        let calls = recorder.calls();
        let sets: Vec<usize> = calls
            .iter()
            .enumerate()
            .filter_map(|(i, call)| matches!(call, Call::SetLinks(_)).then_some(i))
            .collect();
        let booted = calls
            .iter()
            .rposition(|call| matches!(call, Call::BootContainer(_)))
            .expect("booted");
        // Every link at t = 0 before the boot, then the walker's as it walks.
        assert_eq!(calls[sets[0]], Call::SetLinks(4));
        assert!(sets[0] < booted, "{calls:?}");
        assert!(sets.len() > 2, "the walker's links follow it: {calls:?}");
        assert!(sets[1..].iter().all(|&i| i > booted), "{calls:?}");
        assert_eq!(calls.last(), Some(&Call::StopMedium));
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_whose_links_cannot_follow_fails_and_removes_its_testbed() {
        let recorder = Recorder::default().refusing_sets_after(1);
        let result = drive(
            &walking(),
            ports(&recorder),
            fake_recorder(&recorder),
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await;
        let Err(RunError::Play {
            source,
            teardown: None,
        }) = result
        else {
            panic!("{result:?}");
        };
        assert!(
            matches!(*source, PlayError::Links(PortError::Refused(_))),
            "{source:?}"
        );
        assert_eq!(recorder.calls().last(), Some(&Call::StopMedium));
    }

    /// Nodes 1, with an EUD, and 4, 100 m apart, and `events`.
    fn with_events(events: &str) -> Plan {
        let run = run(&format!(
            "{}eud = {{ attached = true }}\n{}{events}",
            still(1, 0.0),
            still(4, 100.0)
        ));
        Plan::of_run(&run, &image())
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_plays_its_events_once_the_containers_booted() {
        let plan = with_events(
            "[[events]]\nat_s = 5\nkind = \"eud_detach\"\nnode = 1\n\
             [[events]]\nat_s = 6\nkind = \"radar\"\nnode = 4\n\
             [[events]]\nat_s = 7\nkind = \"link_cut\"\nnodes = [1, 4]\n",
        );
        let recorder = Recorder::default();
        let ended = drive(
            &plan,
            ports(&recorder),
            fake_recorder(&recorder),
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await
        .expect("run");
        assert_eq!(ended, Ending::Elapsed);
        let calls = recorder.calls();
        let booted = calls
            .iter()
            .rposition(|call| matches!(call, Call::BootContainer(_)))
            .expect("booted");
        let node = |n: u8| NodeId::new(n).expect("ID");
        let played: Vec<Call> = calls[booted + 1..]
            .iter()
            .copied()
            .take_while(|call| !matches!(call, Call::RemoveContainer(_)))
            .collect();
        assert_eq!(
            played,
            [
                // The traffic runs from t = 0 until the testbed is removed.
                Call::StartRecording,
                Call::SetLinkState(Netns::Eud(node(1)), LinkState::Down),
                Call::SimulateRadar(Radio::new(node(4), Band::Mesh5)),
                // The cut, both directions on both bands.
                Call::SetLinks(4),
                Call::StopRecording,
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_traffic_starts_at_t_0_and_stops_at_the_end_before_the_testbed_is_removed() {
        let recorder = Recorder::default();
        let start = Instant::now();
        drive(
            &plan(),
            ports(&recorder),
            fake_recorder(&recorder),
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await
        .expect("run");
        let calls = recorder.timed_calls();
        let at = |wanted: Call| {
            calls
                .iter()
                .position(|&(_, call)| call == wanted)
                .unwrap_or_else(|| panic!("{wanted:?} in {calls:?}"))
        };
        let (started, stopped) = (at(Call::StartRecording), at(Call::StopRecording));
        let booted = at(Call::BootContainer(NodeId::new(3).expect("ID")));
        let removed = at(Call::RemoveContainer(NodeId::new(3).expect("ID")));
        assert!(
            booted < started && started < stopped && stopped < removed,
            "{calls:?}"
        );
        assert_eq!(calls[started].0, start, "at t = 0");
        assert_eq!(calls[stopped].0, start + MINUTE, "at the end");
    }

    #[tokio::test(start_paused = true)]
    async fn a_recorder_slow_to_start_does_not_lengthen_the_hold() {
        let recorder = Recorder::default();
        let start = Instant::now();
        let ended = drive(
            &plan(),
            ports(&recorder),
            fake_recorder(&recorder).slow_to_start(Duration::from_secs(5)),
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await
        .expect("run");
        assert_eq!(ended, Ending::Elapsed);
        let calls = recorder.timed_calls();
        let stopped = calls
            .iter()
            .find(|&&(_, call)| call == Call::StopRecording)
            .unwrap_or_else(|| panic!("stopped in {calls:?}"));
        // The duration counts from t = 0, when the recorder is told to start (ADR-105 item 4).
        assert_eq!(stopped.0, start + MINUTE, "{calls:?}");
    }

    #[test]
    fn a_recorder_that_fails_to_stop_is_reported_before_an_event_log_that_fails_to_close() {
        let recorder = || Err(PlayError::Links(PortError::NoReply));
        let log = || Err(EventLogError::WriterGone);
        for (case, stopped, closed, expected) in [
            ("both fine", Ok(()), Ok(()), None),
            ("the recorder", recorder(), Ok(()), Some("links-failed")),
            ("the log", Ok(()), log(), Some("event-log-failed")),
            ("both", recorder(), log(), Some("links-failed")),
        ] {
            let reported = stopped_and_closed(stopped, closed).err();
            assert_eq!(reported.as_ref().map(PlayError::kind), expected, "{case}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_whose_traffic_fails_ends_with_it_and_stops_it_before_removing_its_testbed() {
        let recorder = Recorder::default();
        let start = Instant::now();
        let traffic = fake_recorder(&recorder).failing_after(Duration::from_secs(6));
        let result = drive(
            &plan(),
            ports(&recorder),
            traffic,
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await;
        let Err(error @ RunError::Play { teardown: None, .. }) = result else {
            panic!("{result:?}");
        };
        assert_eq!(error.kind(), "traffic-failed");
        assert_eq!(start.elapsed(), Duration::from_secs(6));
        let calls = recorder.calls();
        let stopped = calls.iter().position(|c| *c == Call::StopRecording);
        let removed = calls
            .iter()
            .position(|c| matches!(c, Call::RemoveContainer(_)));
        assert!(stopped.is_some() && stopped < removed, "{calls:?}");
        assert_eq!(calls.last(), Some(&Call::StopMedium));
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_whose_traffic_cannot_start_removes_its_testbed_at_once() {
        let recorder = Recorder::failing([Call::StartRecording]);
        let start = Instant::now();
        let result = drive(
            &plan(),
            ports(&recorder),
            fake_recorder(&recorder),
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await;
        let Err(error @ RunError::Play { teardown: None, .. }) = result else {
            panic!("{result:?}");
        };
        assert_eq!(error.kind(), "traffic-failed");
        assert_eq!(start.elapsed(), Duration::ZERO);
        let calls = recorder.calls();
        assert!(
            !calls.contains(&Call::StopRecording),
            "never running: {calls:?}"
        );
        assert_eq!(calls.last(), Some(&Call::StopMedium));
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_whose_event_fails_ends_with_it_and_removes_its_testbed() {
        let plan = with_events("[[events]]\nat_s = 6\nkind = \"radar\"\nnode = 4\n");
        let radar = Call::SimulateRadar(Radio::new(NodeId::new(4).expect("ID"), Band::Mesh5));
        let recorder = Recorder::failing([radar]);
        let start = Instant::now();
        let result = drive(
            &plan,
            ports(&recorder),
            fake_recorder(&recorder),
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await;
        let Err(error @ RunError::Play { teardown: None, .. }) = result else {
            panic!("{result:?}");
        };
        assert_eq!(error.kind(), "event-failed");
        assert_eq!(start.elapsed(), Duration::from_secs(6));
        assert_eq!(recorder.calls().last(), Some(&Call::StopMedium));
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_that_ends_during_a_nodes_boot_removes_all_of_its_testbed() {
        let node = |n: u8| NodeId::new(n).expect("ID");
        let plan = with_events(
            "[[events]]\nat_s = 5\nkind = \"crash\"\nnode = 4\n\
             [[events]]\nat_s = 50\nkind = \"node_up\"\nnode = 4\n",
        );
        // The setup's boot, at once; node 4's boot after its crash, longer than the run.
        let recorder = Recorder::default()
            .lasting([(Call::BootContainer(node(4)), Duration::from_secs(3600))]);
        let ended = drive(
            &plan,
            ports(&recorder),
            fake_recorder(&recorder),
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await
        .expect("run");
        assert_eq!(ended, Ending::Elapsed);
        let calls = recorder.calls();
        let boot = calls
            .iter()
            .rposition(|call| *call == Call::BootContainer(node(4)))
            .expect("booting");
        // The traffic stops first: its sockets are in the testbed's namespaces.
        assert_eq!(calls.get(boot + 1), Some(&Call::StopRecording), "{calls:?}");
        let mut removal = calls[boot + 2..].to_vec();
        // The containers are removed at once, in no set order.
        removal[..2].sort_by_key(|call| {
            let Call::RemoveContainer(n) = call else {
                panic!("not a container's removal: {call:?}");
            };
            *n
        });
        assert_eq!(
            removal,
            [
                Call::RemoveContainer(node(1)),
                Call::RemoveContainer(node(4)),
                Call::DestroyRadios,
                Call::DeleteNamespace(Netns::Node(node(4))),
                Call::DeleteNamespace(Netns::Eud(node(1))),
                Call::DeleteNamespace(Netns::Node(node(1))),
                Call::StopMedium,
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_link_cut_at_t_0_is_cut_in_the_links_set_before_the_boot() {
        let plan = with_events("[[events]]\nat_s = 0\nkind = \"link_cut\"\nnodes = [1, 4]\n");
        let recorder = Recorder::default();
        drive(
            &plan,
            ports(&recorder),
            fake_recorder(&recorder),
            event_log(),
            MINUTE,
            future::pending(),
        )
        .await
        .expect("run");
        // The four directions, both bands, set once, before the boot; the cue at t = 0 finds
        // nothing left to set.
        let updates = recorder.updates();
        assert_eq!(updates.len(), 4, "{updates:?}");
        assert!(updates.iter().all(|u| u.snr == CUT_SNR), "{updates:?}");
        let sets: Vec<Call> = recorder
            .calls()
            .into_iter()
            .filter(|call| matches!(call, Call::SetLinks(_)))
            .collect();
        assert_eq!(sets, [Call::SetLinks(4)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_removes_its_testbed_however_the_hold_ends() {
        for (stop, ending) in [(None, Ending::Elapsed), (Some(()), Ending::Stopped)] {
            let recorder = Recorder::default();
            let stop = async move {
                match stop {
                    Some(()) => {}
                    None => future::pending().await,
                }
            };
            let ended = drive(
                &plan(),
                ports(&recorder),
                fake_recorder(&recorder),
                event_log(),
                MINUTE,
                stop,
            )
            .await
            .expect("run");
            assert_eq!(ended, ending);
            assert_eq!(recorder.calls().last(), Some(&Call::StopMedium));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_whose_medium_stops_fails_and_removes_its_testbed() {
        let recorder = Recorder::default();
        let medium_dies = {
            let recorder = recorder.clone();
            async move {
                tokio::time::sleep(Duration::from_secs(10)).await;
                recorder.stop_medium();
                future::pending::<()>().await;
            }
        };
        let start = Instant::now();
        let plan = plan();
        let result = tokio::select! {
            result = drive(&plan, ports(&recorder), fake_recorder(&recorder),
            event_log(), MINUTE, future::pending()) => result,
            () = medium_dies => unreachable!("stops the medium, then waits forever"),
        };
        assert!(
            matches!(result, Err(RunError::MediumStopped { teardown: None })),
            "{result:?}"
        );
        assert_eq!(start.elapsed(), Duration::from_secs(10));
        let calls = recorder.calls();
        let removal = &calls[calls.len().saturating_sub(5)..];
        assert_eq!(
            removal,
            [
                Call::RemoveContainer(NodeId::new(3).expect("ID")),
                Call::DestroyRadios,
                Call::DeleteNamespace(Netns::Eud(NodeId::new(3).expect("ID"))),
                Call::DeleteNamespace(Netns::Node(NodeId::new(3).expect("ID"))),
                Call::StopMedium,
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_testbed_that_cannot_be_built_is_not_held() {
        for failing in [
            Call::StartMedium(2),
            Call::AddEudLink(NodeId::new(3).expect("ID")),
            Call::PrepareContainer(NodeId::new(3).expect("ID")),
            Call::BootContainer(NodeId::new(3).expect("ID")),
        ] {
            let recorder = Recorder::failing([failing]);
            let start = Instant::now();
            let result = drive(
                &plan(),
                ports(&recorder),
                fake_recorder(&recorder),
                event_log(),
                MINUTE,
                future::pending(),
            )
            .await;
            assert!(
                matches!(result, Err(RunError::Setup(_))),
                "{failing:?}: {result:?}"
            );
            assert_eq!(start.elapsed(), Duration::ZERO, "{failing:?}");
        }
    }
}
