// SPDX-FileCopyrightText: 2026 Alessandro Ferrara
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The airtime's files (ADR-112, ADR-113), in the run's `metrics/`, a row set per second of the
//! run: `t_s` is the second's start, as the other files write times. A file's columns are its
//! record's fields.
//!
//! - `airtime.csv`, [`AirtimeRecord`]: a row for each band, transmitting node (empty for an
//!   address no node has) and category with a frame in the second. `bytes` are the frames'
//!   lengths without FCS; `airtime_us` the time they kept the medium.
//! - `channel.csv`, [`ChannelRecord`]: a row for every band each second: `busy_us` the airtime of
//!   every frame, `control_us` of the control traffic (REQ-NET-06) and `flood_us` of batman-adv's
//!   floods ([`Share`]), each share of the second in % exact to its µs, four decimals; `missed`
//!   the frames not accounted.
//!
//! [`read_channel`] and [`read_airtime`] read `channel.csv` and `airtime.csv` back, for the run's
//! asserts (ADR-127, ADR-134).
//!
//! [`Share`]: super::frame::Share

use std::fs::File;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use skein_common::identity::NodeId;
use skein_common::radio::Band;
use skein_sim_model::records::{AirtimeSample, ChannelSecond};

use super::account::{Channel, Second, Totals};
use super::frame::Category;
use super::units::RunSecond;
use crate::testbed::csv::{
    self, CsvError, FileSpec, Fixed, ReadError, Record, RowProblem, RunTime, Writer, WriterGone,
    micros, node,
};

/// The files, in the order of their indices.
const AIRTIME: usize = 0;
const CHANNEL: usize = 1;
/// Their names, in the run's `metrics/`.
const AIRTIME_FILE: &str = "airtime.csv";
const CHANNEL_FILE: &str = "channel.csv";

/// A row of one of the airtime's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AirtimeRow {
    /// A band, node and category in a second.
    Airtime {
        /// The second.
        second: RunSecond,
        /// The band.
        band: Band,
        /// The transmitting node.
        node: Option<NodeId>,
        /// The category.
        category: Category,
        /// Its frames.
        totals: Totals,
    },
    /// A band in a second.
    Channel {
        /// The second.
        second: RunSecond,
        /// The band.
        band: Band,
        /// Its frames.
        channel: Channel,
    },
}

impl AirtimeRow {
    /// The rows of `second`: its airtime, then its channels.
    pub(super) fn of(at: RunSecond, second: &Second) -> impl Iterator<Item = Self> + '_ {
        let airtime = second
            .airtime
            .iter()
            .map(move |(&(band, node, category), &totals)| Self::Airtime {
                second: at,
                band,
                node,
                category,
                totals,
            });
        let channels = second
            .channels
            .iter()
            .map(move |(&band, &channel)| Self::Channel {
                second: at,
                band,
                channel,
            });
        airtime.chain(channels)
    }
}

/// A row of `airtime.csv` as it is written (`S`: `&'static str`) and read (`String`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AirtimeRecord<S> {
    t_s: RunTime,
    band: S,
    node: Option<u8>,
    category: S,
    frames: u64,
    tries: u64,
    bytes: u64,
    airtime_us: u64,
}

/// A row of `channel.csv` as it is written (`S`: `&'static str`) and read (`String`). A share of
/// the second in % is its µs with four decimals.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChannelRecord<S> {
    t_s: RunTime,
    band: S,
    frames: u64,
    busy_us: u64,
    busy_pct: Fixed<4>,
    control_us: u64,
    control_pct: Fixed<4>,
    flood_us: u64,
    flood_pct: Fixed<4>,
    missed: u64,
}

impl Record for AirtimeRow {
    fn file(&self) -> usize {
        match self {
            Self::Airtime { .. } => AIRTIME,
            Self::Channel { .. } => CHANNEL,
        }
    }

    fn write(&self, csv: &mut ::csv::Writer<File>) -> Result<(), ::csv::Error> {
        match *self {
            Self::Airtime {
                second,
                band,
                node,
                category,
                totals,
            } => csv.serialize(AirtimeRecord::<&str> {
                t_s: RunTime::of(second.start()),
                band: band.into(),
                node: node.map(NodeId::get),
                category: category.into(),
                frames: totals.frames,
                tries: totals.tries,
                bytes: totals.bytes.get(),
                airtime_us: micros(totals.time),
            }),
            Self::Channel {
                second,
                band,
                channel,
            } => {
                let [busy, control, flood] =
                    [channel.busy, channel.control, channel.flood].map(micros);
                csv.serialize(ChannelRecord::<&str> {
                    t_s: RunTime::of(second.start()),
                    band: band.into(),
                    frames: channel.frames,
                    busy_us: busy,
                    busy_pct: Fixed::from(busy),
                    control_us: control,
                    control_pct: Fixed::from(control),
                    flood_us: flood,
                    flood_pct: Fixed::from(flood),
                    missed: channel.missed,
                })
            }
        }
    }
}

/// The recorder's end of the channel to the airtime's writer.
pub(super) type Rows = csv::Rows<AirtimeRow>;

/// Hands the rows of the seconds `seconds` to `rows`' writer, and has them written out.
pub(super) async fn write_seconds(
    rows: &Rows,
    seconds: &[(RunSecond, Second)],
) -> Result<(), WriterGone> {
    if seconds.is_empty() {
        return Ok(());
    }
    for (at, second) in seconds {
        for row in AirtimeRow::of(*at, second) {
            rows.send(row).await?;
        }
    }
    rows.flush().await
}

/// Makes the airtime's files in `dir` with their headers, and starts their writer.
pub(super) fn start(dir: &Path) -> Result<(Rows, Writer), CsvError> {
    let files = [
        FileSpec::new::<AirtimeRecord<String>>(dir.join(AIRTIME_FILE))?,
        FileSpec::new::<ChannelRecord<String>>(dir.join(CHANNEL_FILE))?,
    ];
    csv::start("airtime rows", &files.map(Some))
}

/// Reads `channel.csv` in `dir`, the run's `metrics/`: each band's seconds.
///
/// # Errors
/// [`ReadError`] if it cannot be read, or is not what the airtime's writer writes.
pub(crate) fn read_channel(dir: &Path) -> Result<Vec<ChannelSecond>, ReadError> {
    csv::read(&dir.join(CHANNEL_FILE), |record: ChannelRecord<String>| {
        Ok(Some(ChannelSecond {
            t: record.t_s.duration(),
            band: record.band.parse().map_err(RowProblem::Name)?,
            busy_pct: record.busy_pct.to_percent(),
            control_pct: record.control_pct.to_percent(),
            flood_pct: record.flood_pct.to_percent(),
        }))
    })
}

/// Reads `airtime.csv` in `dir`, the run's `metrics/`: each band's frames and their airtime in each
/// second, by transmitter and category.
///
/// # Errors
/// [`ReadError`] if it cannot be read, or is not what the airtime's writer writes.
pub(crate) fn read_airtime(dir: &Path) -> Result<Vec<AirtimeSample>, ReadError> {
    csv::read(&dir.join(AIRTIME_FILE), |record: AirtimeRecord<String>| {
        Ok(Some(AirtimeSample {
            t: record.t_s.duration(),
            band: record.band.parse()?,
            node: record.node.map(node).transpose()?,
            category: record.category.parse()?,
            frames: record.frames,
            airtime: Duration::from_micros(record.airtime_us),
        }))
    })
}

#[cfg(test)]
mod tests;
