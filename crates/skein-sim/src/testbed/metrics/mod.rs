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
//! that fails is skipped, counted by kind, and logged once a minute with the last of its kind; only
//! sockets that cannot be made at the start end the run.
//!
//! hwsim's survey is invented (noise −92 dBm, 12.5 % busy, `mac80211_hwsim_get_survey`), so none is
//! read: a channel's busy time in the simulator comes from the airtime accounting (S2.12).
//!
//! [`ThreadedMetrics`] runs the sampling on a thread of its own, with a runtime of its own;
//! `watch` is what runs there, and what the tests run on a paused clock with fake nodes.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;
use std::future::{self, Future};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::future::join_all;
use skein_common::config::NodeId;
use skein_common::identity::MacAddress;
use skein_common::name::{TextForm, UnknownName};
use skein_common::regulatory::Band;
use strum::{Display, EnumString, IntoStaticStr, VariantArray};
use thiserror::Error;
use tokio::time::{Instant, MissedTickBehavior};
use tracing::warn;

use self::netlink::NetnsStates;
use self::rows::{MetricRow, Rows};
use super::batman::{BatmanError, Neighbour, Route};
use super::csv::{CsvError, WriterGone};
use super::events::PlayError;
use super::genl::ReplyError;
use super::ports::PortError;
use super::recorder::{Recorder, ThreadFailure, Threaded, WorkError};
use crate::output::RunDir;

mod netlink;
mod nl80211;
mod rows;

/// How often every node is sampled (08 §2.1).
pub const PERIOD: Duration = Duration::from_secs(1);
/// How often failed dumps are logged, by kind.
const FAILURES_LOGGED_EVERY: u32 = 60;

/// A node's mesh interface, named for its band.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interface {
    band: Band,
    index: u32,
    channel: Option<Channel>,
}

impl Interface {
    /// The interface of `band` at `index`, on `channel` if it has one.
    #[must_use]
    pub const fn new(band: Band, index: u32, channel: Option<Channel>) -> Self {
        Self {
            band,
            index,
            channel,
        }
    }

    /// Its band.
    #[must_use]
    pub const fn band(&self) -> Band {
        self.band
    }

    /// Its interface index, which its stations are dumped by.
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// Its channel, if it is on one.
    #[must_use]
    pub const fn channel(&self) -> Option<Channel> {
        self.channel
    }
}

/// The channel an interface operates on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    /// Its primary channel's centre, MHz.
    pub frequency_mhz: u32,
    /// Its width.
    pub width: Width,
    /// The centre of the whole channel, MHz, if the kernel gives it.
    pub center1_mhz: Option<u32>,
}

/// A channel's width, as nl80211 gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Width {
    /// 20 MHz without HT.
    NoHt20,
    /// This many MHz.
    Mhz(u32),
    /// 80+80 MHz.
    Mhz80Plus80,
}

/// The text of the `width` column: `20-noht`, the MHz, or `80+80`.
impl fmt::Display for Width {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHt20 => f.write_str("20-noht"),
            Self::Mhz(mhz) => write!(f, "{mhz}"),
            Self::Mhz80Plus80 => f.write_str("80+80"),
        }
    }
}

/// A mesh peer link's state. The text form is `iw`'s.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Display, EnumString, IntoStaticStr, VariantArray,
)]
#[strum(parse_err_ty = UnknownName, parse_err_fn = UnknownName::of::<Self>)]
pub enum Plink {
    /// No link yet.
    #[strum(to_string = "LISTEN")]
    Listen,
    /// An open frame sent.
    #[strum(to_string = "OPN_SNT")]
    OpenSent,
    /// An open frame received.
    #[strum(to_string = "OPN_RCVD")]
    OpenReceived,
    /// A confirm frame received.
    #[strum(to_string = "CNF_RCVD")]
    ConfirmReceived,
    /// Established.
    #[strum(to_string = "ESTAB")]
    Established,
    /// Closing.
    #[strum(to_string = "HOLDING")]
    Holding,
    /// Blocked.
    #[strum(to_string = "BLOCKED")]
    Blocked,
}

impl TextForm for Plink {
    const WHAT: &'static str = "peer link state";
}

/// A mesh station: a peer heard on an interface, as nl80211 reports it. A field the kernel left out
/// is `None`; the counters are cumulative, as the kernel keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Station {
    /// The peer's address on the band.
    pub address: MacAddress,
    /// The peer link's state.
    pub plink: Option<Plink>,
    /// The last frame's signal, dBm.
    pub signal_dbm: Option<i8>,
    /// The average signal, dBm.
    pub signal_avg_dbm: Option<i8>,
    /// Rate control's expected throughput, kbit/s.
    pub expected_kbps: Option<u32>,
    /// The last transmit rate, in multiples of 100 kbit/s.
    pub tx_bitrate: Option<u32>,
    /// The last receive rate, in multiples of 100 kbit/s.
    pub rx_bitrate: Option<u32>,
    /// How long since the peer was last heard.
    pub inactive: Option<Duration>,
    /// Frames sent to it.
    pub tx_packets: Option<u32>,
    /// Retries of those.
    pub tx_retries: Option<u32>,
    /// Frames to it that failed.
    pub tx_failed: Option<u32>,
    /// Frames received from it.
    pub rx_packets: Option<u32>,
}

/// One node's state, read from its kernel.
pub trait NodeState {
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
pub trait NodeStates {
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
) -> MetricsError {
    let mut opened = Vec::with_capacity(nodes.len());
    for &node in nodes {
        match states.open(node).await {
            Ok(state) => opened.push((node, state)),
            Err(source) => return MetricsError::Open { node, source },
        }
    }
    let mut ticks = tokio::time::interval_at(start, PERIOD);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut failures = Failures::default();
    loop {
        ticks.tick().await;
        let samples = opened
            .iter_mut()
            .map(|(node, state)| sample(*node, state, rows, start));
        for sampled in join_all(samples).await {
            match sampled {
                Ok(failed) => failures.add(failed),
                Err(gone) => return gone.into(),
            }
        }
        if let Err(gone) = rows.flush().await {
            return gone.into();
        }
        failures.tick();
    }
}

/// The run's time now.
fn since(start: Instant) -> Duration {
    Instant::now().saturating_duration_since(start)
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

/// Failed dumps by kind since they were last logged, each kind with its count and its last
/// failure, and the samples since.
#[derive(Debug, Default)]
struct Failures {
    by_kind: BTreeMap<&'static str, (u64, ScrapeError)>,
    samples: u32,
}

impl Failures {
    fn add(&mut self, failed: Vec<ScrapeError>) {
        for error in failed {
            match self.by_kind.entry(error.kind()) {
                Entry::Vacant(first) => {
                    first.insert((1, error));
                }
                Entry::Occupied(mut more) => {
                    let (count, last) = more.get_mut();
                    *count = count.saturating_add(1);
                    *last = error;
                }
            }
        }
    }

    /// One more sample of every node: after [`FAILURES_LOGGED_EVERY`], the failures are logged.
    fn tick(&mut self) {
        self.samples = self.samples.saturating_add(1);
        if self.samples < FAILURES_LOGGED_EVERY {
            return;
        }
        for (kind, (failed, last)) in std::mem::take(&mut self.by_kind) {
            let error: &(dyn std::error::Error + 'static) = &last;
            warn!(%kind, failed, error, "metrics dumps failed in the last minute");
        }
        self.samples = 0;
    }
}

/// The run's metrics on a thread of their own, with a runtime of their own (ADR-111): the nodes'
/// states read in their namespaces under `netns`, the rows written into the run's directory.
#[derive(Debug)]
pub struct ThreadedMetrics {
    nodes: Vec<NodeId>,
    netns: PathBuf,
    dir: RunDir,
}

impl ThreadedMetrics {
    /// The metrics of `nodes`, in their namespaces under `netns`, written into `dir`.
    #[must_use]
    pub fn new(nodes: Vec<NodeId>, netns: &Path, dir: RunDir) -> Self {
        Self {
            nodes,
            netns: netns.to_owned(),
            dir,
        }
    }

    /// Makes the metrics' files and starts their thread.
    fn spawn(&self, start: Instant) -> Result<Threaded<MetricsError>, MetricsError> {
        let (rows, writer) = rows::start(&self.dir.metrics())?;
        let nodes = self.nodes.clone();
        let states = NetnsStates::new(&self.netns);
        let start = start.into_std();
        Ok(Threaded::spawn("metrics", writer, move || async move {
            watch(&nodes, &states, &rows, Instant::from_std(start)).await
        })?)
    }
}

impl Recorder for ThreadedMetrics {
    type Recording = Threaded<MetricsError>;

    fn start(
        &mut self,
        start: Instant,
    ) -> impl Future<Output = Result<Threaded<MetricsError>, PlayError>> + Send {
        future::ready(self.spawn(start).map_err(PlayError::Metrics))
    }
}

/// Why one dump of a node failed.
#[derive(Debug, Error)]
pub enum ScrapeError {
    /// The request failed.
    #[error("a dump")]
    Port(#[from] PortError),
    /// batman-adv's reply is not what was asked.
    #[error("batman-adv's reply")]
    Batman(#[from] BatmanError),
    /// nl80211's interface dump failed.
    #[error("an nl80211 interface dump")]
    Nl80211(#[source] wl_nl80211::Nl80211Error),
    /// A station dump's reply is not what was asked.
    #[error("nl80211's station dump")]
    Stations(#[source] ReplyError),
}

impl ScrapeError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Port(e) => e.kind(),
            Self::Batman(e) => e.kind(),
            Self::Nl80211(_) => "nl80211-interfaces",
            Self::Stations(_) => "nl80211-stations",
        }
    }
}

/// Why the run's metrics failed.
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
    /// The rows' writer stopped; its own error, once known, replaces this.
    #[error("the metrics' writer stopped")]
    WriterGone,
    /// The rows could not be written.
    #[error("writing the metrics")]
    Rows(#[source] CsvError),
    /// The metrics' thread failed.
    #[error("the metrics' thread")]
    Thread(#[source] ThreadFailure),
}

impl From<WriterGone> for MetricsError {
    fn from(WriterGone: WriterGone) -> Self {
        Self::WriterGone
    }
}

impl From<CsvError> for MetricsError {
    fn from(error: CsvError) -> Self {
        Self::Rows(error)
    }
}

impl From<ThreadFailure> for MetricsError {
    fn from(failure: ThreadFailure) -> Self {
        match failure {
            ThreadFailure::Writer(e) => Self::Rows(e),
            failure @ (ThreadFailure::Spawn(_)
            | ThreadFailure::Runtime(_)
            | ThreadFailure::Task(_)) => Self::Thread(failure),
        }
    }
}

impl WorkError for MetricsError {
    fn is_writer_gone(&self) -> bool {
        matches!(self, Self::WriterGone)
    }
}

impl MetricsError {
    /// Stable, low-cardinality label for logs and metrics.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Open { source, .. } => source.kind(),
            Self::WriterGone => "metrics-writer-gone",
            Self::Rows(e) => e.kind(),
            Self::Thread(e) => e.kind(),
        }
    }
}

#[cfg(test)]
mod tests;
