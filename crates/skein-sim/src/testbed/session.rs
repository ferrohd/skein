// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A run on simhost (ADR-093): `skein-sim run` takes the run lock, removes what an earlier run left,
//! builds the testbed, holds it for the scenario's duration or until it is told to stop, and removes
//! it. `skein-sim clean` removes the leftovers alone.

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use thiserror::Error;
use tracing::info;

use super::genl::Genl;
use super::lifecycle::{self, CleanFailed, Ports, SetupFailed, TeardownFailed};
use super::links::Rtnl;
use super::lock::{LOCK_FILE, LockError, RunLock};
use super::netns::{NETNS_DIR, NetnsFiles};
use super::plan::{Netns, Plan};
use super::ports::{Links, Namespaces, PortError, Radios};
use crate::scenario::Run;

/// Where a run keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// The run lock.
    pub lock: PathBuf,
    /// The named network namespaces.
    pub netns: PathBuf,
}

impl Paths {
    /// simhost's: [`LOCK_FILE`], [`NETNS_DIR`].
    #[must_use]
    pub fn simhost() -> Self {
        Self {
            lock: PathBuf::from(LOCK_FILE),
            netns: PathBuf::from(NETNS_DIR),
        }
    }
}

/// How a run's hold ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// The scenario's duration elapsed.
    Elapsed,
    /// It was told to stop first.
    Stopped,
}

/// Holds for `duration`, or until `stop` completes. A stop that came before the hold (a signal
/// during setup, kept by its handler) ends it at once.
pub async fn hold(duration: Duration, stop: impl Future<Output = ()>) -> Ending {
    tokio::select! {
        biased;
        () = stop => Ending::Stopped,
        () = tokio::time::sleep(duration) => Ending::Elapsed,
    }
}

/// Builds `plan` with `ports`, holds it, and removes it.
///
/// # Errors
/// [`RunError::Setup`] if it cannot be built (what was built is removed), [`RunError::Teardown`] if
/// it cannot all be removed.
pub async fn drive<R, N, L>(
    plan: &Plan,
    ports: Ports<R, N, L>,
    duration: Duration,
    stop: impl Future<Output = ()>,
) -> Result<Ending, RunError>
where
    R: Radios + Send,
    N: Namespaces + Send,
    L: Links + Send,
{
    let up = lifecycle::up(plan, ports).await?;
    let ending = hold(duration, stop).await;
    info!(?ending, "removing the testbed");
    up.down().await?;
    Ok(ending)
}

/// Runs `run` on simhost: the lock, the leftovers of an earlier run, then [`drive`] with the
/// kernel's ports.
///
/// # Errors
/// [`RunError`]: the lock is held, leftovers cannot be removed, a socket cannot be opened, or
/// [`drive`] fails.
pub async fn run(
    run: &Run,
    paths: &Paths,
    stop: impl Future<Output = ()>,
) -> Result<Ending, RunError> {
    let _lock = RunLock::acquire(&paths.lock)?;
    let mut namespaces = NetnsFiles::new(&paths.netns);
    lifecycle::clean(&mut namespaces).await?;
    let ports = Ports {
        radios: Genl::connect(&paths.netns).map_err(RunError::Connect)?,
        namespaces,
        links: Rtnl::connect(&paths.netns).map_err(RunError::Connect)?,
    };
    drive(&Plan::of(run), ports, run.duration(), stop).await
}

/// Removes what an earlier run left, under the run lock.
///
/// # Errors
/// [`RunError::Lock`] if a run is active, [`RunError::Clean`] if leftovers cannot be removed.
pub async fn clean(paths: &Paths) -> Result<Vec<Netns>, RunError> {
    let _lock = RunLock::acquire(&paths.lock)?;
    Ok(lifecycle::clean(&mut NetnsFiles::new(&paths.netns)).await?)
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
    /// A netlink socket could not be opened.
    #[error("connecting to the kernel")]
    Connect(#[source] PortError),
    /// The testbed could not be built.
    #[error("building the testbed")]
    Setup(#[from] SetupFailed),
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
            let start = Instant::now();
            let stop = async move {
                match stop_after {
                    Some(after) => tokio::time::sleep(after).await,
                    None => future::pending().await,
                }
            };
            assert_eq!(
                hold(MINUTE, stop).await,
                ending,
                "stop after {stop_after:?}"
            );
            assert_eq!(start.elapsed(), lasted, "stop after {stop_after:?}");
        }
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
            assert_eq!(
                recorder.calls().last(),
                Some(&Call::DeleteNamespace(Netns::Node(
                    NodeId::new(3).expect("ID")
                )))
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_testbed_that_cannot_be_built_is_not_held() {
        let recorder = Recorder::failing([Call::AddEudLink(NodeId::new(3).expect("ID"))]);
        let start = Instant::now();
        let result = drive(&plan(), ports(&recorder), MINUTE, future::pending()).await;
        assert!(matches!(result, Err(RunError::Setup(_))), "{result:?}");
        assert_eq!(start.elapsed(), Duration::ZERO);
    }
}
