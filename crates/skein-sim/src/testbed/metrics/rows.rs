// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The metrics' files (ADR-111), in the run's `metrics/`; a file's columns are its record's
//! fields. Times are seconds from the run's t = 0 to the microsecond, when the row's dump
//! answered; `node` is the node sampled. Every MAC comes with the node it belongs to (`*_node`,
//! 04 §9), empty for an address that is no node's. Rates are Mb/s, exact: to the kbit/s (three
//! decimals) for the throughputs, to the 100 kbit/s (one decimal) for the bitrates
//! ([`Throughput`], [`Bitrate`]). Frequencies are whole MHz, as nl80211 gives them ([`Mhz`]).
//!
//! - `originators.csv`, [`OriginatorRecord`]: the best route to each originator.
//! - `neighbours.csv`, [`NeighbourRecord`].
//! - `stations.csv`, [`StationRecord`]: the counters cumulative, as the kernel keeps them.
//! - `interfaces.csv`, [`InterfaceRecord`]: empty channel columns for an interface on no channel.
//!
//! A column the kernel left out of a reply is empty. [`read_routes`], [`read_stations`] and
//! [`read_interfaces`] read `originators.csv`, `stations.csv` and `interfaces.csv` back, for the
//! run's asserts (ADR-133, ADR-134).

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use skein_common::identity::{MacAddress, NodeId};
use skein_common::regulatory::{Band, Khz};
use skein_sim_model::records::{InterfaceSample, RouteSample, StationSample};

use crate::testbed::csv::{
    self, CsvError, FileSpec, Fixed, ReadError, Record, RowProblem, RunTime, Writer, millis, node,
};
use crate::testbed::netlink::batman::{Neighbour, Route};
use crate::testbed::netlink::nl80211::{Interface, Signal, Station, Width};
use crate::testbed::netlink::rate::{Bitrate, Throughput};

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

/// A MAC as the files write it, and its node's ID if it is a node's (04 §9).
fn address(mac: MacAddress) -> (String, Option<u8>) {
    (mac.to_string(), mac.decode().map(|(node, _)| node.get()))
}

/// A row of `originators.csv` as it is written (`S`: `&'static str`) and read (`String`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OriginatorRecord<S> {
    t_s: RunTime,
    node: u8,
    originator: String,
    originator_node: Option<u8>,
    next_hop: String,
    next_hop_node: Option<u8>,
    band: S,
    throughput_mbps: Fixed<3>,
    last_seen_ms: u64,
}

/// A row of `neighbours.csv` as it is written (`S`: `&'static str`), and as its columns are taken
/// from it (`String`): no run reads the file back.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct NeighbourRecord<S> {
    t_s: RunTime,
    node: u8,
    neighbour: String,
    neighbour_node: Option<u8>,
    band: S,
    throughput_mbps: Fixed<3>,
    last_seen_ms: u64,
}

/// A row of `stations.csv` as it is written (`S`: `&'static str`) and read (`String`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StationRecord<S> {
    t_s: RunTime,
    node: u8,
    band: S,
    station: String,
    station_node: Option<u8>,
    plink: Option<S>,
    signal_dbm: Option<i8>,
    signal_avg_dbm: Option<i8>,
    expected_mbps: Option<Fixed<3>>,
    tx_bitrate_mbps: Option<Fixed<1>>,
    rx_bitrate_mbps: Option<Fixed<1>>,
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
    frequency_mhz: Option<Mhz>,
    width: Option<S>,
    center1_mhz: Option<Mhz>,
}

/// A frequency as the files write it, in MHz: [`Khz`]'s text, whole MHz for each one nl80211 gives
/// in MHz (`NL80211_ATTR_WIPHY_FREQ`, `NL80211_ATTR_CENTER_FREQ1`), and read back only whole, into a
/// [`Khz`] that holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mhz(Khz);

impl Serialize for Mhz {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Mhz {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mhz = u32::deserialize(deserializer)?;
        Khz::checked_from_mhz(mhz)
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom(format_args!("{mhz} MHz is beyond u32 kHz")))
    }
}

/// A throughput as the files write it, in Mb/s, exactly: to the kbit/s.
fn throughput_mbps(throughput: Throughput) -> Fixed<3> {
    Fixed::from(throughput.kbps())
}

/// A bitrate as the files write it, in Mb/s, exactly: to the 100 kbit/s.
fn bitrate_mbps(bitrate: Bitrate) -> Fixed<1> {
    Fixed::from(bitrate.units_of_100kbps())
}

impl Record for MetricRow {
    fn file(&self) -> usize {
        match self {
            Self::Route { .. } => ORIGINATORS,
            Self::Neighbour { .. } => NEIGHBOURS,
            Self::Station { .. } => STATIONS,
            Self::Interface { .. } => INTERFACES,
        }
    }

    fn write(&self, csv: &mut ::csv::Writer<File>) -> Result<(), ::csv::Error> {
        match *self {
            Self::Route { t, node, route } => {
                let (originator, originator_node) = address(route.originator);
                let (next_hop, next_hop_node) = address(route.next_hop);
                csv.serialize(OriginatorRecord::<&str> {
                    t_s: RunTime::of(t),
                    node: node.get(),
                    originator,
                    originator_node,
                    next_hop,
                    next_hop_node,
                    band: route.band.into(),
                    throughput_mbps: throughput_mbps(route.throughput),
                    last_seen_ms: millis(route.last_seen),
                })
            }
            Self::Neighbour { t, node, neighbour } => {
                let (address, neighbour_node) = address(neighbour.address);
                csv.serialize(NeighbourRecord::<&str> {
                    t_s: RunTime::of(t),
                    node: node.get(),
                    neighbour: address,
                    neighbour_node,
                    band: neighbour.band.into(),
                    throughput_mbps: throughput_mbps(neighbour.throughput),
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
                csv.serialize(StationRecord::<&str> {
                    t_s: RunTime::of(t),
                    node: node.get(),
                    band: band.into(),
                    station: address,
                    station_node,
                    plink: station.plink.map(Into::into),
                    signal_dbm: station.signal.map(Signal::dbm),
                    signal_avg_dbm: station.signal_avg.map(Signal::dbm),
                    expected_mbps: station.expected_throughput.map(throughput_mbps),
                    tx_bitrate_mbps: station.tx_bitrate.map(bitrate_mbps),
                    rx_bitrate_mbps: station.rx_bitrate.map(bitrate_mbps),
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
                    t_s: RunTime::of(t),
                    node: node.get(),
                    band: interface.band().into(),
                    frequency_mhz: channel.map(|c| Mhz(c.frequency)),
                    width: channel.and_then(|c| c.width).map(Into::into),
                    center1_mhz: channel.and_then(|c| c.center1).map(Mhz),
                })
            }
        }
    }
}

/// The samplers' end of the channel to the metrics' writer.
pub(super) type Rows = csv::Rows<MetricRow>;

/// Makes the metrics' files in `dir` with their headers, and starts their writer.
pub(super) fn start(dir: &Path) -> Result<(Rows, Writer), CsvError> {
    let files = [
        FileSpec::new::<OriginatorRecord<String>>(dir.join(ORIGINATORS_FILE))?,
        FileSpec::new::<NeighbourRecord<String>>(dir.join(NEIGHBOURS_FILE))?,
        FileSpec::new::<StationRecord<String>>(dir.join(STATIONS_FILE))?,
        FileSpec::new::<InterfaceRecord<String>>(dir.join(INTERFACES_FILE))?,
    ];
    csv::start("metrics rows", &files.map(Some))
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
        |record: OriginatorRecord<String>| {
            let (Some(originator), Some(next_hop)) = (record.originator_node, record.next_hop_node)
            else {
                return Ok(None);
            };
            Ok(Some(RouteSample {
                t: record.t_s.duration(),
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
    csv::read(&dir.join(STATIONS_FILE), |record: StationRecord<String>| {
        Ok(Some(StationSample {
            t: record.t_s.duration(),
            node: node(record.node)?,
            band: record.band.parse()?,
            plink: record.plink.as_deref().map(str::parse).transpose()?,
        }))
    })
}

/// Reads `interfaces.csv` in `dir`, the run's `metrics/`: each node's mesh interfaces, as each
/// dump gave them, on a channel or on none.
///
/// # Errors
/// [`ReadError`] if it cannot be read, or is not what the metrics' writer writes.
pub(crate) fn read_interfaces(dir: &Path) -> Result<Vec<InterfaceSample>, ReadError> {
    csv::read(
        &dir.join(INTERFACES_FILE),
        |record: InterfaceRecord<String>| {
            if let Some(width) = &record.width {
                width.parse::<Width>()?;
            }
            Ok(Some(InterfaceSample {
                t: record.t_s.duration(),
                node: node(record.node)?,
                band: record.band.parse()?,
                frequency: record.frequency_mhz.map(|Mhz(khz)| khz),
            }))
        },
    )
}

#[cfg(test)]
mod tests;
