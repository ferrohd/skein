// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The metrics' files (ADR-111), in the run's `metrics/`. Times are seconds from the run's t = 0
//! to the microsecond, when the row's dump answered; `node` is the node sampled. Every MAC comes
//! with the node it belongs to (`*_node`, 04 §9), empty for an address that is no node's. Rates are
//! Mb/s, exact: to the kbit/s (three decimals) for the throughputs, to the 100 kbit/s (one decimal)
//! for the bitrates.
//!
//! - `originators.csv`: `t_s,node,originator,originator_node,next_hop,next_hop_node,band,
//!   throughput_mbps,last_seen_ms`, the best route to each originator.
//! - `neighbours.csv`: `t_s,node,neighbour,neighbour_node,band,throughput_mbps,last_seen_ms`.
//! - `stations.csv`: `t_s,node,band,station,station_node,plink,signal_dbm,signal_avg_dbm,
//!   expected_mbps,tx_bitrate_mbps,rx_bitrate_mbps,inactive_ms,tx_packets,tx_retries,tx_failed,
//!   rx_packets`; the counters cumulative, as the kernel keeps them.
//! - `interfaces.csv`: `t_s,node,band,frequency_mhz,width,center1_mhz`; empty channel columns
//!   for an interface on no channel.
//!
//! A column the kernel left out of a reply is empty. [`read_routes`], [`read_stations`] and
//! [`read_interfaces`] read `originators.csv`, `stations.csv` and `interfaces.csv` back, for the
//! run's asserts (ADR-133, ADR-134).

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize, Serializer};
use skein_common::identity::{MacAddress, NodeId};
use skein_common::regulatory::Band;
use skein_sim_model::records::{InterfaceSample, RouteSample, StationSample};

use super::{Interface, Station, Width};
use crate::testbed::batman::{Neighbour, Route, Throughput};
use crate::testbed::csv::{
    self, CsvError, FileSpec, ReadError, Record, RowProblem, RunTime, Sink, Writer, WriterGone,
    node,
};

/// The files, in the run's `metrics/`.
const ORIGINATORS_FILE: &str = "originators.csv";
const NEIGHBOURS_FILE: &str = "neighbours.csv";
const STATIONS_FILE: &str = "stations.csv";
const INTERFACES_FILE: &str = "interfaces.csv";

/// The files, in the order of their indices.
const ORIGINATORS: usize = 0;
const NEIGHBOURS: usize = 1;
const STATIONS: usize = 2;
const INTERFACES: usize = 3;

const ORIGINATOR_COLUMNS: [&str; 9] = [
    "t_s",
    "node",
    "originator",
    "originator_node",
    "next_hop",
    "next_hop_node",
    "band",
    "throughput_mbps",
    "last_seen_ms",
];
const NEIGHBOUR_COLUMNS: [&str; 7] = [
    "t_s",
    "node",
    "neighbour",
    "neighbour_node",
    "band",
    "throughput_mbps",
    "last_seen_ms",
];
const STATION_COLUMNS: [&str; 16] = [
    "t_s",
    "node",
    "band",
    "station",
    "station_node",
    "plink",
    "signal_dbm",
    "signal_avg_dbm",
    "expected_mbps",
    "tx_bitrate_mbps",
    "rx_bitrate_mbps",
    "inactive_ms",
    "tx_packets",
    "tx_retries",
    "tx_failed",
    "rx_packets",
];
const INTERFACE_COLUMNS: [&str; 6] = [
    "t_s",
    "node",
    "band",
    "frequency_mhz",
    "width",
    "center1_mhz",
];

/// A row of one of the metrics' files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MetricRow {
    /// A best route of `node`'s.
    Route {
        /// When its dump answered.
        t: Duration,
        /// The node sampled.
        node: NodeId,
        /// The route.
        route: Route,
    },
    /// A neighbour of `node`'s.
    Neighbour {
        /// When its dump answered.
        t: Duration,
        /// The node sampled.
        node: NodeId,
        /// The neighbour.
        neighbour: Neighbour,
    },
    /// A station of `node`'s interface on `band`.
    Station {
        /// When its dump answered.
        t: Duration,
        /// The node sampled.
        node: NodeId,
        /// The interface's band.
        band: Band,
        /// The station.
        station: Station,
    },
    /// A mesh interface of `node`'s.
    Interface {
        /// When its dump answered.
        t: Duration,
        /// The node sampled.
        node: NodeId,
        /// The interface.
        interface: Interface,
    },
}

/// Mb/s from the bitrates' multiples of 100 kbit/s: one decimal.
#[derive(Debug, Clone, Copy)]
struct Hundreds(u32);

impl Serialize for Hundreds {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{}.{}", self.0 / 10, self.0 % 10))
    }
}

/// Mb/s from kbit/s: three decimals.
#[derive(Debug, Clone, Copy)]
struct Kilos(u32);

impl Serialize for Kilos {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&format_args!("{}.{:03}", self.0 / 1000, self.0 % 1000))
    }
}

/// A MAC as the files write it, and its node's ID if it is a node's (04 §9).
fn address(mac: MacAddress) -> (String, Option<u8>) {
    (mac.to_string(), mac.decode().map(|(node, _)| node.get()))
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

const fn mbps(throughput: Throughput) -> Kilos {
    Kilos(throughput.kbps())
}

/// A row of `originators.csv` as it is written (`S`: `&'static str`, `K`: [`Kilos`]) and read
/// (`String`, `String`: the throughput is not read).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OriginatorRecord<S, K> {
    t_s: RunTime,
    node: u8,
    originator: String,
    originator_node: Option<u8>,
    next_hop: String,
    next_hop_node: Option<u8>,
    band: S,
    throughput_mbps: K,
    last_seen_ms: u64,
}

#[derive(Debug, Serialize)]
struct NeighbourRecord {
    t_s: RunTime,
    node: u8,
    neighbour: String,
    neighbour_node: Option<u8>,
    band: &'static str,
    throughput_mbps: Kilos,
    last_seen_ms: u64,
}

/// A row of `stations.csv` as it is written (`S`: `&'static str`, `K`: [`Kilos`], `H`:
/// [`Hundreds`]) and read (`String` each: the rates are not read).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StationRecord<S, K, H> {
    t_s: RunTime,
    node: u8,
    band: S,
    station: String,
    station_node: Option<u8>,
    plink: Option<S>,
    signal_dbm: Option<i8>,
    signal_avg_dbm: Option<i8>,
    expected_mbps: Option<K>,
    tx_bitrate_mbps: Option<H>,
    rx_bitrate_mbps: Option<H>,
    inactive_ms: Option<u64>,
    tx_packets: Option<u32>,
    tx_retries: Option<u32>,
    tx_failed: Option<u32>,
    rx_packets: Option<u32>,
}

/// A row of `interfaces.csv` as it is written (`S`: `&'static str`) and read (`String`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InterfaceRecord<S> {
    t_s: RunTime,
    node: u8,
    band: S,
    frequency_mhz: Option<u32>,
    width: Option<S>,
    center1_mhz: Option<u32>,
}

impl MetricRow {
    /// The index of its file.
    const fn file(&self) -> usize {
        match self {
            Self::Route { .. } => ORIGINATORS,
            Self::Neighbour { .. } => NEIGHBOURS,
            Self::Station { .. } => STATIONS,
            Self::Interface { .. } => INTERFACES,
        }
    }
}

impl Record for MetricRow {
    fn write(&self, csv: &mut ::csv::Writer<File>) -> Result<(), ::csv::Error> {
        match *self {
            Self::Route { t, node, route } => {
                let (originator, originator_node) = address(route.originator);
                let (next_hop, next_hop_node) = address(route.next_hop);
                csv.serialize(OriginatorRecord::<&str, Kilos> {
                    t_s: RunTime(t),
                    node: node.get(),
                    originator,
                    originator_node,
                    next_hop,
                    next_hop_node,
                    band: route.band.into(),
                    throughput_mbps: mbps(route.throughput),
                    last_seen_ms: millis(route.last_seen),
                })
            }
            Self::Neighbour { t, node, neighbour } => {
                let (address, neighbour_node) = address(neighbour.address);
                csv.serialize(NeighbourRecord {
                    t_s: RunTime(t),
                    node: node.get(),
                    neighbour: address,
                    neighbour_node,
                    band: neighbour.band.into(),
                    throughput_mbps: mbps(neighbour.throughput),
                    last_seen_ms: millis(neighbour.last_seen),
                })
            }
            Self::Station {
                t,
                node,
                band,
                station,
            } => {
                let (address, station_node) = address(station.address);
                csv.serialize(StationRecord::<&str, Kilos, Hundreds> {
                    t_s: RunTime(t),
                    node: node.get(),
                    band: band.into(),
                    station: address,
                    station_node,
                    plink: station.plink.map(Into::into),
                    signal_dbm: station.signal_dbm,
                    signal_avg_dbm: station.signal_avg_dbm,
                    expected_mbps: station.expected_kbps.map(Kilos),
                    tx_bitrate_mbps: station.tx_bitrate.map(Hundreds),
                    rx_bitrate_mbps: station.rx_bitrate.map(Hundreds),
                    inactive_ms: station.inactive.map(millis),
                    tx_packets: station.tx_packets,
                    tx_retries: station.tx_retries,
                    tx_failed: station.tx_failed,
                    rx_packets: station.rx_packets,
                })
            }
            Self::Interface { t, node, interface } => {
                let channel = interface.channel();
                csv.serialize(InterfaceRecord::<&str> {
                    t_s: RunTime(t),
                    node: node.get(),
                    band: interface.band().into(),
                    frequency_mhz: channel.map(|c| c.frequency_mhz),
                    width: channel.and_then(|c| c.width).map(Into::into),
                    center1_mhz: channel.and_then(|c| c.center1_mhz),
                })
            }
        }
    }
}

/// The samplers' end of the channel to the metrics' writer.
#[derive(Debug, Clone)]
pub(super) struct Rows(Sink<MetricRow>);

impl Rows {
    /// A channel whose other end the caller reads: for the tests.
    #[cfg(test)]
    pub(super) fn channel() -> (Self, tokio::sync::mpsc::Receiver<csv::Message<MetricRow>>) {
        let (sink, receiver) = Sink::channel();
        (Self(sink), receiver)
    }

    /// Hands `row` to the writer, into its file.
    pub(super) async fn send(&self, row: MetricRow) -> Result<(), WriterGone> {
        self.0.send(row.file(), row).await
    }

    /// Asks the writer to write out what each file holds.
    pub(super) async fn flush(&self) -> Result<(), WriterGone> {
        self.0.flush().await
    }
}

/// Makes the metrics' files in `dir` with their headers, and starts their writer.
pub(super) fn start(dir: &Path) -> Result<(Rows, Writer), CsvError> {
    let spec = |name: &str, columns: &'static [&'static str]| {
        Some(FileSpec {
            path: dir.join(name),
            columns,
        })
    };
    let files = [
        spec(ORIGINATORS_FILE, &ORIGINATOR_COLUMNS),
        spec(NEIGHBOURS_FILE, &NEIGHBOUR_COLUMNS),
        spec(STATIONS_FILE, &STATION_COLUMNS),
        spec(INTERFACES_FILE, &INTERFACE_COLUMNS),
    ];
    let (sink, writer) = csv::start("metrics rows", &files)?;
    Ok((Rows(sink), writer))
}

/// Reads `originators.csv` in `dir`, the run's `metrics/`: each node's best route to each
/// originator, as each dump gave it. A route to or through an address that is no node's is no
/// route of the run's, and is left out.
///
/// # Errors
/// [`ReadError`] if it cannot be read, or is not what the metrics' writer writes.
pub(crate) fn read_routes(dir: &Path) -> Result<Vec<RouteSample>, ReadError> {
    csv::read(
        &dir.join(ORIGINATORS_FILE),
        &ORIGINATOR_COLUMNS,
        |record: OriginatorRecord<String, String>| {
            let (Some(originator), Some(next_hop)) = (record.originator_node, record.next_hop_node)
            else {
                return Ok(None);
            };
            Ok(Some(RouteSample {
                t: record.t_s.0,
                node: node(record.node)?,
                originator: node(originator)?,
                next_hop: node(next_hop)?,
                band: record.band.parse().map_err(RowProblem::Name)?,
            }))
        },
    )
}

/// Reads `stations.csv` in `dir`, the run's `metrics/`: each mesh station of each interface, as
/// each dump gave it, with its peer link's state.
///
/// # Errors
/// [`ReadError`] if it cannot be read, or is not what the metrics' writer writes.
pub(crate) fn read_stations(dir: &Path) -> Result<Vec<StationSample>, ReadError> {
    csv::read(
        &dir.join(STATIONS_FILE),
        &STATION_COLUMNS,
        |record: StationRecord<String, String, String>| {
            Ok(Some(StationSample {
                t: record.t_s.0,
                node: node(record.node)?,
                band: record.band.parse()?,
                plink: record.plink.as_deref().map(str::parse).transpose()?,
            }))
        },
    )
}

/// Reads `interfaces.csv` in `dir`, the run's `metrics/`: each node's mesh interfaces, as each
/// dump gave them, on a channel or on none.
///
/// # Errors
/// [`ReadError`] if it cannot be read, or is not what the metrics' writer writes.
pub(crate) fn read_interfaces(dir: &Path) -> Result<Vec<InterfaceSample>, ReadError> {
    csv::read(
        &dir.join(INTERFACES_FILE),
        &INTERFACE_COLUMNS,
        |record: InterfaceRecord<String>| {
            if let Some(width) = &record.width {
                width.parse::<Width>()?;
            }
            Ok(Some(InterfaceSample {
                t: record.t_s.0,
                node: node(record.node)?,
                band: record.band.parse()?,
                frequency_mhz: record.frequency_mhz,
            }))
        },
    )
}

#[cfg(test)]
mod tests;
