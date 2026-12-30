// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The run's metrics (08 §2.6, ADR-111): every node's state, read from its kernel each second and
//! written into the run's `metrics/`, a file per kind of row.
//!
//! At the run's t = 0 and then every second, every node is sampled at once, its dumps one after the
//! other: the best route to each originator and the neighbours batman-adv hears ([`Route`],
//! [`Neighbour`]), the mesh interfaces with their channels, and each interface's mesh stations
//! (nl80211). Each row carries the run's time its dump answered. A node that is off or booting has
//! no mesh interface and no wireless interface: it gives no rows, which is not a failure. A dump
//! that fails is skipped, counted by kind, and logged once a minute with the last of its kind, and
//! when the metrics stop; only sockets that cannot be made at the start end the run.
//!
//! hwsim's survey is invented (noise −92 dBm, 12.5 % busy, `mac80211_hwsim_get_survey`), so none is
//! read: a channel's busy time in the simulator comes from the airtime accounting (S2.12).
//!
//! [`ThreadedMetrics`] runs the sampling on a thread of its own, with a runtime of its own;
//! `watch` is what runs there, and what the tests run on a paused clock with fake nodes.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::future::join_all;
use skein_common::identity::NodeId;
use thiserror::Error;
use tokio::time::Instant;

pub(crate) use self::netlink::{NetnsState, NetnsStates};
use self::rows::{MetricRow, Rows};
use super::clock::{since, ticks};
use super::csv::WriterGone;
use super::ports::PortError;
use super::recorder::{ByKind, Counted, RecorderError, Threaded, ThreadedRecorder, WorkError};
use crate::output::RunDir;
use crate::testbed::netlink::batman::{BatmanError, Neighbour, Route};
use crate::testbed::netlink::nl80211::{Interface, Station, StationError};

mod netlink;
// Part of the netlink code, which the rest of skein-sim, this module too, reads through
// `testbed::netlink`'s exports.
pub(super) mod nl80211;
mod rows;

pub(crate) use rows::{read_interfaces, read_routes, read_stations};

/// How often every node is sampled (08 §2.1).
pub(crate) const PERIOD: Duration = Duration::from_secs(1);
/// How often failed dumps are logged, by kind.
const FAILURES_LOGGED_EVERY: u32 = 60;

/// One node's state, read from its kernel.
pub(crate) trait NodeState {
    /// The best route to each originator of the node's mesh interface; none without one.
    fn routes(&mut self) -> impl Future<Output = Result<Vec<Route>, ScrapeError>> + Send;

    /// The neighbours of the node's mesh interface; none without one.
    fn neighbours(&mut self) -> impl Future<Output = Result<Vec<Neighbour>, ScrapeError>> + Send;

    /// The node's mesh interfaces, named for their bands.
    fn interfaces(&mut self) -> impl Future<Output = Result<Vec<Interface>, ScrapeError>> + Send;

    /// The mesh stations of `interface`; none if it went away.
    fn stations(
        &mut self,
        interface: Interface,
    ) -> impl Future<Output = Result<Vec<Station>, ScrapeError>> + Send;
}

/// Every node's state: opened once per node, for the run.
pub(crate) trait NodeStates {
    /// One node's.
    type State: NodeState + Send;

    /// Opens `node`'s.
    fn open(&self, node: NodeId) -> impl Future<Output = Result<Self::State, PortError>> + Send;
}

/// Samples `nodes` with `states` from `start`, the run's t = 0, and every [`PERIOD`] after,
/// handing the rows to `rows` and having them written out after each sample. Returns only if the
/// nodes' states cannot be opened or the rows cannot be written.
async fn watch<S: NodeStates>(
    nodes: &[NodeId],
    states: &S,
    rows: &Rows,
    start: Instant,
) -> RecorderError<MetricsError> {
    let mut opened = Vec::with_capacity(nodes.len());
    for &node in nodes {
        match states.open(node).await {
            Ok(state) => opened.push((node, state)),
            Err(source) => return MetricsError::Open { node, source }.into(),
        }
    }
    let mut ticks = ticks(start, PERIOD);
    // Dropped with the work when the metrics stop, which logs the failures left.
    let mut failures = Failures::new(FAILURES_LOGGED_EVERY);
    loop {
        ticks.tick().await;
        let samples = opened
            .iter_mut()
            .map(|(node, state)| sample(*node, state, rows, start));
        for sampled in join_all(samples).await {
            match sampled {
                Ok(failed) => failures.extend(failed),
                Err(gone) => return gone.into(),
            }
        }
        if let Err(gone) = rows.flush().await {
            return gone.into();
        }
        failures.tick();
    }
}

/// Samples one node: its rows go to `rows`; its failed dumps are returned.
async fn sample<S: NodeState>(
    node: NodeId,
    state: &mut S,
    rows: &Rows,
    start: Instant,
) -> Result<Vec<ScrapeError>, WriterGone> {
    let mut failed = Vec::new();
    match state.routes().await {
        Ok(routes) => {
            let t = since(start);
            for route in routes {
                rows.send(MetricRow::Route { t, node, route }).await?;
            }
        }
        Err(e) => failed.push(e),
    }
    match state.neighbours().await {
        Ok(neighbours) => {
            let t = since(start);
            for neighbour in neighbours {
                rows.send(MetricRow::Neighbour { t, node, neighbour })
                    .await?;
            }
        }
        Err(e) => failed.push(e),
    }
    let interfaces = match state.interfaces().await {
        Ok(interfaces) => interfaces,
        Err(e) => {
            failed.push(e);
            return Ok(failed);
        }
    };
    let t = since(start);
    for &interface in &interfaces {
        rows.send(MetricRow::Interface { t, node, interface })
            .await?;
    }
    for interface in interfaces {
        match state.stations(interface).await {
            Ok(stations) => {
                let t = since(start);
                let band = interface.band();
                for station in stations {
                    rows.send(MetricRow::Station {
                        t,
                        node,
                        band,
                        station,
                    })
                    .await?;
                }
            }
            Err(e) => failed.push(e),
        }
    }
    Ok(failed)
}

/// Failed dumps by kind, logged every [`FAILURES_LOGGED_EVERY`] samples of every node.
type Failures = ByKind<ScrapeError>;

/// The run's metrics on a thread of their own, with a runtime of their own (ADR-111): the nodes'
/// states read in their namespaces under `netns`, the rows written into the run's directory.
#[derive(Debug)]
pub(crate) struct ThreadedMetrics {
    nodes: Vec<NodeId>,
    netns: PathBuf,
    dir: RunDir,
}

impl ThreadedMetrics {
    /// The metrics of `nodes`, in their namespaces under `netns`, written into `dir`.
    #[must_use]
    pub(crate) fn new(nodes: Vec<NodeId>, netns: &Path, dir: RunDir) -> Self {
        Self {
            nodes,
            netns: netns.to_owned(),
            dir,
        }
    }
}

impl ThreadedRecorder for ThreadedMetrics {
    type Error = MetricsError;

    /// Makes the metrics' files and starts their thread.
    fn spawn(&self, start: Instant) -> Result<Threaded<MetricsError>, RecorderError<MetricsError>> {
        let (rows, writer) = rows::start(&self.dir.metrics())?;
        let nodes = self.nodes.clone();
        let states = NetnsStates::new(&self.netns);
        let start = start.into_std();
        Ok(Threaded::spawn("metrics", writer, async move {
            watch(&nodes, &states, &rows, Instant::from_std(start)).await
        })?)
    }
}

/// Why one dump of a node failed.
#[derive(Debug, Error)]
pub(crate) enum ScrapeError {
    /// The request failed.
    #[error("a dump")]
    Port(#[from] PortError),
    /// batman-adv's reply is not what was asked.
    #[error("batman-adv's reply")]
    Batman(#[from] BatmanError),
    /// nl80211's interface dump failed.
    #[error("an nl80211 interface dump")]
    Nl80211(#[source] wl_nl80211::Nl80211Error),
    /// nl80211's station dump failed: the kernel refused it, or wl-nl80211 could not decode it.
    #[error("an nl80211 station dump")]
    StationDump(#[source] wl_nl80211::Nl80211Error),
    /// A station dump's reply is not what was asked.
    #[error("nl80211's station dump")]
    Stations(#[source] StationError),
}

impl Counted for ScrapeError {
    const LOGGED_AS: &'static str = "metrics dumps failed in the last minute";

    fn kind(&self) -> &'static str {
        match self {
            Self::Port(e) => e.kind(),
            Self::Batman(e) => e.kind(),
            Self::Nl80211(_) => "nl80211-interfaces",
            Self::StationDump(_) | Self::Stations(_) => "nl80211-stations",
        }
    }
}

/// Why the run's metrics failed, beyond what every recorder shares ([`RecorderError`]).
#[derive(Debug, Error)]
pub enum MetricsError {
    /// A node's state could not be opened in its namespace.
    #[error("opening node {node}'s state")]
    Open {
        /// The node.
        node: NodeId,
        /// Why.
        #[source]
        source: PortError,
    },
}

impl WorkError for MetricsError {
    fn kind(&self) -> &'static str {
        match self {
            Self::Open { source, .. } => source.kind(),
        }
    }
}

#[cfg(test)]
mod tests;
