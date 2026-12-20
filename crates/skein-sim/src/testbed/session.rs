// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run on simhost (ADR-093, ADR-096): `skein-sim run` takes the run lock, removes what an earlier
//! run left, builds the testbed, holds it for the scenario's duration, until it is told to stop or
//! until its medium stops, and removes it. `skein-sim clean` removes the leftovers alone.

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use thiserror::Error;
use tracing::{error, info};

use super::genl::Genl;
use super::lifecycle::{self, CleanFailed, Leftovers, Ports, SetupFailed, TeardownFailed};
use super::links::Rtnl;
use super::lock::{LOCK_FILE, LockError, RunLock};
use super::medium::{WMEDIUMD_CONFIG, WMEDIUMD_SOCKET, Wmediumd};
use super::netns::{NETNS_DIR, NetnsFiles};
use super::plan::Plan;
use super::ports::{Links, Medium, MediumWatch, Namespaces, PortError, Radios};
use super::systemd::Systemd;
use crate::scenario::Run;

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
}

impl Paths {
    /// simhost's: [`LOCK_FILE`], [`NETNS_DIR`], [`WMEDIUMD_CONFIG`], [`WMEDIUMD_SOCKET`].
    #[must_use]
    pub fn simhost() -> Self {
        Self {
            lock: PathBuf::from(LOCK_FILE),
            netns: PathBuf::from(NETNS_DIR),
            wmediumd_config: PathBuf::from(WMEDIUMD_CONFIG),
            wmediumd_socket: PathBuf::from(WMEDIUMD_SOCKET),
        }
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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// As a run ends: [`Ending`].
    Ended(Ending),
    /// The medium stopped: hwsim then gives every radio a perfect medium, so the run cannot go on.
    MediumStopped,
}

/// Holds for `duration`, until `stop` completes, or until the medium stops. A stop that came before
/// the hold (a signal during setup, kept by its handler) ends it at once.
pub async fn hold(
    duration: Duration,
    stop: impl Future<Output = ()>,
    medium: &mut MediumWatch,
) -> Held {
    tokio::select! {
        biased;
        () = stop => Held::Ended(Ending::Stopped),
        () = medium.stopped() => Held::MediumStopped,
        () = tokio::time::sleep(duration) => Held::Ended(Ending::Elapsed),
    }
}

/// Builds `plan` with `ports`, holds it, and removes it.
///
/// # Errors
/// [`RunError::Setup`] if it cannot be built (what was built is removed), [`RunError::MediumStopped`]
/// if the medium stopped during the hold, [`RunError::Teardown`] if it cannot all be removed.
pub async fn drive<R, N, L, M>(
    plan: &Plan,
    ports: Ports<R, N, L, M>,
    duration: Duration,
    stop: impl Future<Output = ()>,
) -> Result<Ending, RunError>
where
    R: Radios + Send,
    N: Namespaces + Send,
    L: Links + Send,
    M: Medium + Send,
{
    let mut up = lifecycle::up(plan, ports).await?;
    let held = hold(duration, stop, up.medium_watch()).await;
    match held {
        Held::MediumStopped => error!("the medium stopped during the run; removing the testbed"),
        Held::Ended(ending) => info!(?ending, "removing the testbed"),
    }
    let removed = up.down().await;
    match (held, removed) {
        (Held::MediumStopped, removed) => Err(RunError::MediumStopped {
            teardown: removed.err(),
        }),
        (Held::Ended(_), Err(failed)) => Err(RunError::Teardown(failed)),
        (Held::Ended(ending), Ok(())) => Ok(ending),
    }
}

/// Runs `run` on simhost: the lock, the leftovers of an earlier run, then [`drive`] with the
/// kernel's and systemd's ports.
///
/// # Errors
/// [`RunError`]: the lock is held, leftovers cannot be removed, a connection cannot be opened, or
/// [`drive`] fails.
pub async fn run(
    run: &Run,
    paths: &Paths,
    stop: impl Future<Output = ()>,
) -> Result<Ending, RunError> {
    let _lock = RunLock::acquire(&paths.lock)?;
    let mut namespaces = NetnsFiles::new(&paths.netns);
    let mut medium = wmediumd(paths).await?;
    lifecycle::clean(&mut namespaces, &mut medium).await?;
    let ports = Ports {
        radios: Genl::connect(&paths.netns).map_err(RunError::Connect)?,
        namespaces,
        links: Rtnl::connect(&paths.netns).map_err(RunError::Connect)?,
        medium,
    };
    drive(&Plan::of(run), ports, run.duration(), stop).await
}

/// Removes what an earlier run left, under the run lock.
///
/// # Errors
/// [`RunError::Lock`] if a run is active, [`RunError::Connect`] if systemd cannot be reached,
/// [`RunError::Clean`] if leftovers cannot be removed.
pub async fn clean(paths: &Paths) -> Result<Leftovers, RunError> {
    let _lock = RunLock::acquire(&paths.lock)?;
    let mut medium = wmediumd(paths).await?;
    Ok(lifecycle::clean(&mut NetnsFiles::new(&paths.netns), &mut medium).await?)
}

/// simhost's wmediumd, through systemd.
async fn wmediumd(paths: &Paths) -> Result<Wmediumd, RunError> {
    let systemd = Systemd::connect()
        .await
        .map_err(|e| RunError::Connect(e.into()))?;
    Ok(Wmediumd::new(
        systemd,
        &paths.wmediumd_config,
        &paths.wmediumd_socket,
    ))
}

/// Why a run failed.
#[derive(Debug, Error)]
pub enum RunError {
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
    /// The testbed could not all be removed.
    #[error("removing the testbed")]
    Teardown(#[from] TeardownFailed),
}

impl RunError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Lock(e) => e.kind(),
            Self::Clean(_) => "clean-failed",
            Self::Connect(_) => "connect-failed",
            Self::Setup(e) => e.kind(),
            Self::MediumStopped { .. } => "medium-stopped",
            Self::Teardown(_) => "teardown-failed",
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
    use crate::testbed::fakes::{Call, Recorder, ports};
    use crate::testbed::plan::Netns;

    const MINUTE: Duration = Duration::from_secs(60);

    fn plan() -> Plan {
        Plan::of_nodes([(NodeId::new(3).expect("ID"), Some(EudLink::Attached))])
    }

    #[tokio::test(start_paused = true)]
    async fn the_hold_lasts_the_duration_unless_told_to_stop_and_a_stop_before_it_ends_it_at_once()
    {
        for (stop_after, ending, lasted) in [
            (None, Held::Ended(Ending::Elapsed), MINUTE),
            (
                Some(Duration::from_secs(5)),
                Held::Ended(Ending::Stopped),
                Duration::from_secs(5),
            ),
            (
                Some(Duration::ZERO),
                Held::Ended(Ending::Stopped),
                Duration::ZERO,
            ),
        ] {
            let (_alarm, mut medium) = MediumWatch::new();
            let start = Instant::now();
            let stop = async move {
                match stop_after {
                    Some(after) => tokio::time::sleep(after).await,
                    None => future::pending().await,
                }
            };
            assert_eq!(
                hold(MINUTE, stop, &mut medium).await,
                ending,
                "stop after {stop_after:?}"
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
            ending = hold(MINUTE, future::pending(), &mut medium) => ending,
            () = ring => unreachable!("rings, then waits forever"),
        };
        assert_eq!(ending, Held::MediumStopped);
        assert_eq!(start.elapsed(), Duration::from_secs(7));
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
        let removal = &calls[calls.len().saturating_sub(4)..];
        assert_eq!(
            removal,
            [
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
