// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run on simhost (ADR-093, ADR-096, ADR-098). `skein-sim run` first prepares the run's plan
//! without touching simhost: the node system the containers boot, every node's own checks with its
//! configuration, and the run's passphrase. Then it takes the run lock, removes what an earlier run
//! left, builds the testbed, holds it for the scenario's duration, until it is told to stop, until
//! its medium stops or until its links cannot follow the nodes, and removes it. The hold's start is
//! the run's t = 0 (ADR-105). `skein-sim clean` removes the leftovers alone.

use std::convert::Infallible;
use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use skein_common::config::{BandVerdict, ConfigError, NodeId};
use thiserror::Error;
use tokio::time::Instant;
use tracing::{error, info};

use super::containers::{ContainerPaths, NodeContainers};
use super::genl::Genl;
use super::lifecycle::{self, CleanFailed, Leftovers, Ports, SetupFailed, TeardownFailed};
use super::links::Rtnl;
use super::lock::{LOCK_FILE, LockError, RunLock};
use super::medium::{WMEDIUMD_CONFIG, WMEDIUMD_SOCKET, Wmediumd};
use super::netns::{NETNS_DIR, NetnsFiles};
use super::node_system::{NODE_SYSTEM, NodeSystem, NodeSystemError};
use super::passphrase;
use super::plan::Plan;
use super::ports::{Containers, Links, Medium, MediumWatch, Namespaces, PortError, Radios};
use super::systemd::Systemd;
use crate::link::LinkPlan;
use crate::scenario::{ImageConfig, ImageConfigError, Run};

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
}

impl Paths {
    /// simhost's: [`LOCK_FILE`], [`NETNS_DIR`], [`WMEDIUMD_CONFIG`], [`WMEDIUMD_SOCKET`],
    /// [`NODE_SYSTEM`] and [`ContainerPaths::simhost`].
    #[must_use]
    pub fn simhost() -> Self {
        Self {
            lock: PathBuf::from(LOCK_FILE),
            netns: PathBuf::from(NETNS_DIR),
            wmediumd_config: PathBuf::from(WMEDIUMD_CONFIG),
            wmediumd_socket: PathBuf::from(WMEDIUMD_SOCKET),
            node_system: PathBuf::from(NODE_SYSTEM),
            containers: ContainerPaths::simhost(),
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
pub enum Held {
    /// As a run ends: [`Ending`].
    Ended(Ending),
    /// The medium stopped: hwsim then gives every radio a perfect medium, so the run cannot go on.
    MediumStopped,
    /// A link's update failed: the medium no longer follows the nodes.
    LinksFailed(PortError),
}

/// Holds for `duration` while `links` keep the medium's links following the nodes, until `stop`
/// completes, the medium stops, or an update fails. A stop that came before the hold (a signal
/// during setup, kept by its handler) ends it at once.
pub async fn hold(
    duration: Duration,
    stop: impl Future<Output = ()>,
    medium: &mut MediumWatch,
    links: impl Future<Output = Result<Infallible, PortError>>,
) -> Held {
    tokio::select! {
        biased;
        () = stop => Held::Ended(Ending::Stopped),
        () = medium.stopped() => Held::MediumStopped,
        failed = links => match failed {
            Err(e) => Held::LinksFailed(e),
            Ok(never) => match never {},
        },
        () = tokio::time::sleep(duration) => Held::Ended(Ending::Elapsed),
    }
}

/// Builds `plan` with `ports`, holds it, and removes it.
///
/// # Errors
/// [`RunError::Setup`] if it cannot be built (what was built is removed), [`RunError::MediumStopped`]
/// if the medium stopped during the hold, [`RunError::Links`] if a link's update failed,
/// [`RunError::Teardown`] if it cannot all be removed.
pub async fn drive<R, N, L, M, C>(
    plan: &Plan,
    ports: Ports<R, N, L, M, C>,
    duration: Duration,
    stop: impl Future<Output = ()>,
) -> Result<Ending, RunError>
where
    R: Radios + Send,
    N: Namespaces + Send,
    L: Links + Send,
    M: Medium + Send,
    C: Containers + Sync,
{
    let mut up = lifecycle::up(plan, ports).await?;
    // t = 0 of the run: its duration, and the nodes' movement, count from here.
    let held = {
        let (medium, links) = up.hold_from(Instant::now());
        hold(duration, stop, medium, links).await
    };
    match &held {
        Held::MediumStopped => error!("the medium stopped during the run; removing the testbed"),
        Held::LinksFailed(e) => {
            let error: &(dyn std::error::Error + 'static) = e;
            error!(
                error,
                "the links cannot follow the nodes; removing the testbed"
            );
        }
        Held::Ended(ending) => info!(?ending, "removing the testbed"),
    }
    let removed = up.down().await;
    match (held, removed) {
        (Held::MediumStopped, removed) => Err(RunError::MediumStopped {
            teardown: removed.err(),
        }),
        (Held::LinksFailed(source), removed) => Err(RunError::Links {
            source,
            teardown: removed.err(),
        }),
        (Held::Ended(_), Err(failed)) => Err(RunError::Teardown(failed)),
        (Held::Ended(ending), Ok(())) => Ok(ending),
    }
}

/// Runs `plan` on simhost for `duration`: the lock, the leftovers of an earlier run, then [`drive`]
/// with the kernel's and systemd's ports.
///
/// # Errors
/// [`RunError`]: the lock is held, leftovers cannot be removed, a connection cannot be opened, or
/// [`drive`] fails.
pub async fn run(
    plan: &Plan,
    paths: &Paths,
    duration: Duration,
    stop: impl Future<Output = ()>,
) -> Result<Ending, RunError> {
    let _lock = RunLock::acquire(&paths.lock)?;
    let systemd = connect().await?;
    let mut namespaces = NetnsFiles::new(&paths.netns);
    let mut medium = wmediumd(systemd.clone(), paths);
    let containers = NodeContainers::new(systemd, paths.containers.clone(), &paths.netns);
    lifecycle::clean(&containers, &mut namespaces, &mut medium).await?;
    let ports = Ports {
        radios: Genl::connect().map_err(RunError::Connect)?,
        namespaces,
        links: Rtnl::connect().map_err(RunError::Connect)?,
        medium,
        containers,
    };
    drive(plan, ports, duration, stop).await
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
    /// A link's update failed during the run; the testbed was removed, in full unless `teardown`
    /// says otherwise.
    #[error("the links could not follow the nodes")]
    Links {
        /// The update's failure.
        #[source]
        source: PortError,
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
            Self::Setup(e) => e.kind(),
            Self::MediumStopped { .. } => "medium-stopped",
            Self::Links { .. } => "links-failed",
            Self::Teardown(e) => e.kind(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future;

    use skein_common::config::NodeId;
    use tokio::time::Instant;

    use super::*;
    use crate::scenario::EudLink;
    use crate::testbed::fakes::{Call, Recorder, image, ports, run};
    use crate::testbed::plan::Netns;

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
            let held = hold(MINUTE, stop, &mut medium, future::pending()).await;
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
            ending = hold(MINUTE, future::pending(), &mut medium, future::pending()) => ending,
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
            Err(PortError::Refused(std::io::Error::other("refused")))
        };
        let held = hold(MINUTE, future::pending(), &mut medium, links).await;
        assert!(
            matches!(held, Held::LinksFailed(PortError::Refused(_))),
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
        let ended = drive(&walking(), ports(&recorder), MINUTE, future::pending())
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
        let result = drive(&walking(), ports(&recorder), MINUTE, future::pending()).await;
        assert!(
            matches!(
                result,
                Err(RunError::Links {
                    source: PortError::Refused(_),
                    teardown: None
                })
            ),
            "{result:?}"
        );
        assert_eq!(recorder.calls().last(), Some(&Call::StopMedium));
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
            let ended = drive(&plan(), ports(&recorder), MINUTE, stop)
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
            result = drive(&plan, ports(&recorder), MINUTE, future::pending()) => result,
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
            let result = drive(&plan(), ports(&recorder), MINUTE, future::pending()).await;
            assert!(
                matches!(result, Err(RunError::Setup(_))),
                "{failing:?}: {result:?}"
            );
            assert_eq!(start.elapsed(), Duration::ZERO, "{failing:?}");
        }
    }
}
